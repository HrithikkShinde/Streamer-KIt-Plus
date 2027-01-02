import { describe, it, expect, vi, afterEach } from "vitest";
import {
  extractTwitchChannelSlug,
  parseTwitchIrcLine,
  parseKickPusherEvent,
  isChatMessageBlocked,
  getWebSandboxRuntime,
  validateBackupBundleJson,
  validateBackupFolderPath,
} from "../webRuntime";
import {
  isChatAlertEvent,
  isDirectMentionOrSuperChat,
  isMessageMentionOrPriority,
  ensureReadableAuthorColor,
  playHeadphoneChime,
  speakPrivateWhisperTts,
  stopWhisperTts,
} from "../chatAudio";
import { getChatEventVisual } from "../chatEvents";
import {
  isSafeEmoteUrl,
  preloadGlobalEmotes,
  renderTextWithEmotes,
  tokenizeTextWithEmotes,
} from "../emotes";
import { biquadMagDb } from "../eqMath";
import type { ChatConfig, ChatMessage, EqFilterBand, MicDspSettings, RouterState, UpdateCheckResult } from "../../types";

function makeMsg(overrides: Partial<ChatMessage> = {}): ChatMessage {
  return {
    id: "m1",
    platform: "twitch",
    author: "ViewerOne",
    color: "#ffffff",
    text: "hello chat",
    badges: [],
    timestamp: "2026-01-01T00:00:00.000Z",
    ...overrides,
  };
}

function makeChatCfg(overrides: Partial<ChatConfig> = {}): ChatConfig {
  return {
    twitch_channel: "demo",
    yt_horizontal_url: "",
    yt_vertical_url: "",
    kick_channel: "",
    kick_chatroom_id: "",
    streamer_name: "AlexStream",
    hide_from_capture: true,
    auto_fade_secs: 10,
    mouse_dodge_enabled: true,
    hud_theme: "minimal",
    opacity: 0.85,
    font_size: 13,
    max_messages: 6,
    hotkeys_enabled: true,
    sound_enabled: true,
    sound_mode: "wakeup",
    sound_style: "soft_pop",
    sound_volume: 0.45,
    sound_cooldown_ms: 2500,
    tts_enabled: false,
    tts_mode: "all",
    tts_volume: 0.55,
    tts_rate: 1.15,
    tts_read_author: true,
    tts_max_chars: 120,
    filter_hide_bots: true,
    filter_hide_commands: true,
    filter_block_links: true,
    filter_block_caps: true,
    filter_blocked_words: "badword, spamphrase",
    filter_blocked_users: "trolluser",
    ...overrides,
  };
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe("Twitch IRC & moderation utilities", () => {
  it("extracts channel slugs from URLs, handles, and raw names", () => {
    expect(extractTwitchChannelSlug("https://www.twitch.tv/Shroud/")).toBe("shroud");
    expect(extractTwitchChannelSlug("#Tarik")).toBe("tarik");
    expect(extractTwitchChannelSlug("  streamer_kit_99  ")).toBe("streamer_kit_99");
    expect(extractTwitchChannelSlug("")).toBe("");
  });

  it("parses IRC PRIVMSG tags, badges, color, and text cleanly", () => {
    const line =
      "@badge-info=;badges=broadcaster/1,subscriber/12;color=#FF4500;display-name=AcePlayer;id=abc-123 :aceplayer!aceplayer@aceplayer.tmi.twitch.tv PRIVMSG #demo :GGs everyone!";
    const parsed = parseTwitchIrcLine(line);
    expect(parsed).not.toBeNull();
    expect(parsed?.author).toBe("AcePlayer");
    expect(parsed?.color).toBe("#FF4500");
    expect(parsed?.text).toBe("GGs everyone!");
    expect(parsed?.badges).toEqual(["broadcaster", "subscriber"]);
    expect(parsed?.id).toBe("abc-123");
    expect(parseTwitchIrcLine("PING :tmi.twitch.tv")).toBeNull();

    const injected =
      "@badge-info=;badges=;color=red;background:url(https://evil.example);display-name=Mallory;id=bad-1 :m!m@m.tmi.twitch.tv PRIVMSG #demo :hello";
    const parsedInjected = parseTwitchIrcLine(injected);
    expect(parsedInjected?.color).toBe("#9146FF");
  });

  it("enforces bot, command, link, caps, blocked word, and blocked user filters", () => {
    const cfg = makeChatCfg({
      filter_blocked_users: "@TrollUser\nSecondTroll, third_troll",
      filter_blocked_words: "badword\nspamphrase, forbidden",
    });
    expect(isChatMessageBlocked(makeMsg({ author: "Nightbot" }), cfg)).toBe(true);
    expect(isChatMessageBlocked(makeMsg({ text: "!uptime" }), cfg)).toBe(true);
    expect(isChatMessageBlocked(makeMsg({ text: "visit https://evil.example" }), cfg)).toBe(true);
    expect(isChatMessageBlocked(makeMsg({ text: "THIS IS ALL CAPS SPAM" }), cfg)).toBe(true);
    expect(isChatMessageBlocked(makeMsg({ text: "contains badword here" }), cfg)).toBe(true);
    expect(isChatMessageBlocked(makeMsg({ text: "contains spamphrase here" }), cfg)).toBe(true);
    expect(isChatMessageBlocked(makeMsg({ author: "TrollUser" }), cfg)).toBe(true);
    expect(isChatMessageBlocked(makeMsg({ author: "secondtroll" }), cfg)).toBe(true);
    expect(isChatMessageBlocked(makeMsg({ text: "Nice clutch!" }), cfg)).toBe(false);
  });
});

describe("chatAudio mention & color helpers", () => {
  it("detects direct mentions and superchats accurately", () => {
    expect(isDirectMentionOrSuperChat(makeMsg({ text: "hey @AlexStream nice shot" }), "AlexStream")).toBe(true);
    expect(isDirectMentionOrSuperChat(makeMsg({ text: "hey @alexstream_fan" }), "AlexStream")).toBe(false);
    expect(isDirectMentionOrSuperChat(makeMsg({ badges: ["superchat"] }), "AlexStream")).toBe(true);
    expect(isMessageMentionOrPriority(makeMsg({ badges: ["moderator"] }), "AlexStream")).toBe(true);
    expect(isMessageMentionOrPriority(makeMsg({ badges: ["subscriber"] }), "AlexStream")).toBe(false);
  });

  it("brightens dark author colors and falls back on invalid hex", () => {
    expect(ensureReadableAuthorColor("not-a-color")).toBe("#a5b4fc");
    expect(ensureReadableAuthorColor("#ffffff")).toBe("#ffffff");
    const brightened = ensureReadableAuthorColor("#000080");
    expect(brightened.startsWith("rgb(")).toBe(true);
  });
});

describe("WebSandboxRuntime IPC hardening", () => {
  it("honors persist=false without crashing and updates live mic/router state", async () => {
    const rt = getWebSandboxRuntime();
    const profile = await rt.invoke<{ settings: MicDspSettings }>("get_mic_profile");
    const updatedMic = await rt.invoke<MicDspSettings>("update_mic_settings", {
      settings: { ...profile.settings, input_gain_db: 3.5 },
      persist: false,
    });
    expect(updatedMic.input_gain_db).toBe(3.5);

    const router = await rt.invoke<RouterState>("refresh_audio_router");
    const fastApps = await rt.invoke<RouterState>("refresh_router_apps");
    expect(Array.isArray(fastApps.available_apps)).toBe(true);
    expect(fastApps.strips.length).toBe(router.strips.length);
    const strip0 = router.strips[0];
    const updatedRouter = await rt.invoke<RouterState>("update_router_strip", {
      strip: { ...strip0, monitor_volume: 0.72 },
      persist: false,
    });
    expect(updatedRouter.strips[0].monitor_volume).toBeCloseTo(0.72, 4);

    const updatedMaster = await rt.invoke<RouterState>("update_router_master", {
      monitorMasterVolume: 0.85,
      streamMasterVolume: 0.9,
      monitorMasterMuted: false,
      streamPrivacyShield: false,
      previewStreamInHeadphones: false,
      autoDuckEnabled: true,
      persist: false,
    });
    expect(updatedMaster.monitor_master_volume).toBeCloseTo(0.85, 4);

    // Discord IEM Headphone Pad mode works cleanly in Web Sandbox with dB clamping and strip filtering
    const iemOn = await rt.invoke<RouterState>("update_discord_iem_mode", {
      enabled: true,
      padDb: 60, // should clamp to 45 dB
      boostStrips: ["Browser", "invalid_strip", "game", "browser"],
      persist: false,
    });
    expect(iemOn.discord_iem_mode).toBe(true);
    expect(iemOn.discord_iem_pad_db).toBe(45);
    expect(iemOn.discord_iem_boost_strips).toEqual(["browser", "game"]);
    expect(iemOn.iem_endpoint?.saved_normal_db).toBe(-6);
    expect(iemOn.iem_endpoint?.current_db).toBe(-51);

    const iemOff = await rt.invoke<RouterState>("update_discord_iem_mode", {
      enabled: false,
      padDb: Number.NaN,
      boostStrips: [],
      persist: false,
    });
    expect(iemOff.discord_iem_mode).toBe(false);
    expect(iemOff.discord_iem_pad_db).toBe(18);
    expect(iemOff.discord_iem_boost_strips).toEqual(["browser"]);
    expect(iemOff.iem_endpoint?.saved_normal_db).toBeNull();
    expect(iemOff.iem_endpoint?.current_db).toBe(-6);
  });

  it("parses valid GitHub asset SHA-256 digests and ignores malformed ones", async () => {
    const validHash = "a".repeat(64);
    const mockFetch = vi.fn().mockResolvedValue({
      ok: true,
      json: async () => [
        {
          tag_name: "v0.1.0-build.12",
          name: "Streamer Kit v0.1.0 (Build 12)",
          published_at: "2026-12-01T00:00:00Z",
          body: "Release notes",
          draft: false,
          assets: [
            {
              name: "StreamerKit-Setup-0.1.0.exe",
              browser_download_url:
                "https://github.com/HrithikkShinde/streamer-kit-plus/releases/download/v0.1.0-build.12/StreamerKit-Setup-0.1.0.exe",
              size: 25_000_000,
              digest: `sha256:${validHash.toUpperCase()}`,
            },
          ],
        },
        {
          tag_name: "linux-latest",
          published_at: "2026-12-02T00:00:00Z",
          draft: false,
          assets: [
            {
              name: "StreamerKit-Setup-0.1.0.exe",
              browser_download_url:
                "https://github.com/HrithikkShinde/Streamer-KIt-Plus/releases/download/linux-latest/StreamerKit-Setup-0.1.0.exe",
              size: 25_000_000,
              digest: `sha256:${validHash}`,
            },
          ],
        },
        {
          tag_name: "windows-latest",
          published_at: "2026-12-02T00:00:00Z",
          draft: false,
          assets: [
            {
              name: "StreamerKit-Setup-0.1.0.exe",
              browser_download_url:
                "https://github.com/HrithikkShinde/Streamer-KIt-Plus/releases/download/windows-latest/StreamerKit-Setup-0.1.0.exe",
              size: 25_000_000,
              digest: `sha256:${validHash}`,
            },
          ],
        },
        {
          tag_name: "v0.1.0-build.11",
          published_at: "2026-11-30T00:00:00Z",
          draft: false,
          assets: [
            {
              name: "StreamerKit-Setup-0.1.0.exe",
              browser_download_url:
                "https://github.com/HrithikkShinde/Streamer-KIt-Plus/releases/download/v0.1.0-build.11/StreamerKit-Setup-0.1.0.exe",
              size: 24_000_000,
              digest: "sha256:not-a-valid-hash",
            },
          ],
        },
      ],
    });
    vi.stubGlobal("fetch", mockFetch);

    const rt = getWebSandboxRuntime();
    const res = await rt.invoke<UpdateCheckResult>("check_for_updates");
    expect(res.releases).toHaveLength(2);
    expect(res.releases[0].asset_sha256).toBe(validHash);
    expect(res.releases[1].asset_sha256).toBeNull();
    expect(res.releases.map((r) => r.tag_name)).not.toContain("linux-latest");
    expect(res.releases.map((r) => r.tag_name)).not.toContain("windows-latest");
  });
});

describe("Emote preload validation", () => {
  it("loads valid emote IDs and rejects unsafe IDs", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn().mockImplementation((url: string) => {
        if (url.includes("7tv.io")) {
          return Promise.resolve({
            ok: true,
            json: async () => ({
              emotes: [
                { name: "KEKW", id: "60ae958e229664e8667aea38" },
                { name: "BAD", id: "../../evil?x=1" },
              ],
            }),
          });
        }
        return Promise.resolve({ ok: true, json: async () => [] });
      })
    );

    await preloadGlobalEmotes();
    const renderedSafe = renderTextWithEmotes("lol KEKW gg");
    expect(Array.isArray(renderedSafe)).toBe(true);
    expect(renderTextWithEmotes("lol BAD gg")).toBe("lol BAD gg");
  });
});

describe("Backup bundle validation & roundtrip", () => {
  it("validates FullBackupBundle JSON and rejects malformed or unsupported versions", () => {
    expect(() => validateBackupBundleJson("not json")).toThrow();
    expect(() => validateBackupBundleJson(JSON.stringify({ schema_version: 99 }))).toThrow();
    expect(() => validateBackupBundleJson(JSON.stringify({ schema_version: 1 }))).toThrow();

    const valid = validateBackupBundleJson(
      JSON.stringify({
        schema_version: 1,
        exported_at: "2026-12-01T00:00:00.000Z",
        app_version: "0.1.0",
        app_settings: { close_to_tray: true, auto_backup_folder: "G:\\My Drive\\StreamerKit" },
        mic_profile: { settings: {} },
        router_config: { strips: [] },
        chat_config: { twitch_channel: "demo" },
        media_config: { filter_mode: "all" },
      })
    );
    expect(valid.schema_version).toBe(1);
    expect(valid.app_version).toBe("0.1.0");
  });

  it("exports and restores backup JSON via WebSandboxRuntime without bot state", async () => {
    const rt = getWebSandboxRuntime();
    const exported = await rt.invoke<string>("export_full_backup");
    const parsed = validateBackupBundleJson(exported);
    expect(parsed.bot_config).toBeUndefined();
    expect(parsed.loyalty_balances).toBeUndefined();

    const msg = await rt.invoke<string>("import_full_backup", { backupJson: exported });
    expect(msg).toContain("Restored Streamer Kit backup");
  });

  it("rejects UNC network shares, traversal segments, control chars, and relative paths for auto-backup", async () => {
    expect(() => validateBackupFolderPath("")).toThrow();
    expect(() => validateBackupFolderPath("relative\\folder")).toThrow();
    expect(() => validateBackupFolderPath("\\\\attacker\\share\\kit")).toThrow();
    expect(() => validateBackupFolderPath("//attacker/share/kit")).toThrow();
    expect(() => validateBackupFolderPath("G:\\My Drive\\..\\Windows")).toThrow();
    expect(() => validateBackupFolderPath("G:\\My Drive\\bad\0path")).toThrow();
    expect(validateBackupFolderPath("  G:\\My Drive\\StreamerKit  ")).toBe(
      "G:\\My Drive\\StreamerKit"
    );

    const rt = getWebSandboxRuntime();
    await expect(
      rt.invoke("save_backup_to_folder", { folderPath: "\\\\evil\\share" })
    ).rejects.toThrow(/UNC/i);

    const seenEvents: string[] = [];
    const u1 = await rt.listen("mic-settings-updated", () => seenEvents.push("mic"));
    const u2 = await rt.listen("router-state-updated", () => seenEvents.push("router"));
    const u3 = await rt.listen("chat-config-updated", () => seenEvents.push("chat"));
    const u4 = await rt.listen("media-config-updated", () => seenEvents.push("media"));
    const u5 = await rt.listen("backup-restored", () => seenEvents.push("backup"));
    try {
      const exported = await rt.invoke<string>("export_full_backup");
      await rt.invoke("import_full_backup", { backupJson: exported });
      expect(seenEvents).toEqual(["mic", "router", "chat", "media", "backup"]);
    } finally {
      u1();
      u2();
      u3();
      u4();
      u5();
    }
  });
});

describe("Mic latency telemetry modes", () => {
  it("reports healthy live latency in both Ultra-Low Latency and Safe modes", async () => {
    const rt = getWebSandboxRuntime();
    const initialSettings = await rt.invoke<Record<string, unknown>>("get_app_settings");
    try {
      await rt.invoke("start_mic_engine", {
        inputDevice: "Studio Voice Test Generator (Browser Sandbox)",
        outputDevice: "CABLE Input (VB-Audio Virtual Cable)",
      });

      await rt.invoke("update_app_settings", {
        settings: { ...initialSettings, ultra_low_latency: true },
      });
      const lowLatMeters = await rt.invoke<{
        running: boolean;
        latency_total_ms?: number;
        latency_health?: string;
      }>("get_mic_meters");
      expect(lowLatMeters.running).toBe(true);
      expect(lowLatMeters.latency_health).toBe("healthy");

      await rt.invoke("update_app_settings", {
        settings: { ...initialSettings, ultra_low_latency: false },
      });
      const safeMeters = await rt.invoke<{
        running: boolean;
        latency_total_ms?: number;
        latency_health?: string;
      }>("get_mic_meters");
      expect(safeMeters.running).toBe(true);
      expect(safeMeters.latency_health).toBe("healthy");
      expect((safeMeters.latency_total_ms ?? 0) - (lowLatMeters.latency_total_ms ?? 0)).toBeGreaterThanOrEqual(
        5
      );
    } finally {
      await rt.invoke("stop_mic_engine");
      await rt.invoke("update_app_settings", { settings: initialSettings });
    }
  });

  it("toggles live mic sidetone monitoring safely and resets on stop", async () => {
    const rt = getWebSandboxRuntime();
    await rt.invoke("stop_mic_engine");
    await expect(rt.invoke("toggle_mic_monitor")).rejects.toThrow(/Start the Mic Engine/i);

    try {
      await rt.invoke("start_mic_engine", {
        inputDevice: "Studio Voice Test Generator (Browser Sandbox)",
        outputDevice: "CABLE Input (VB-Audio Virtual Cable)",
      });

      const on = await rt.invoke<boolean>("toggle_mic_monitor");
      expect(on).toBe(true);
      const metersOn = await rt.invoke<{ monitoring: boolean }>("get_mic_meters");
      expect(metersOn.monitoring).toBe(true);

      // Verify switching Raw (bypass: true) vs Filtered (bypass: false) keeps live monitoring active
      const prof = await rt.invoke<{ settings: Record<string, unknown> }>("get_mic_profile");
      await rt.invoke("update_mic_settings", {
        settings: { ...prof.settings, bypass: true },
        persist: false,
      });
      const rawMeters = await rt.invoke<{ monitoring: boolean }>("get_mic_meters");
      expect(rawMeters.monitoring).toBe(true);
      await rt.invoke("update_mic_settings", {
        settings: { ...prof.settings, bypass: false },
        persist: false,
      });
      const filteredMeters = await rt.invoke<{ monitoring: boolean }>("get_mic_meters");
      expect(filteredMeters.monitoring).toBe(true);

      const off = await rt.invoke<boolean>("toggle_mic_monitor");
      expect(off).toBe(false);
      const metersOff = await rt.invoke<{ monitoring: boolean }>("get_mic_meters");
      expect(metersOff.monitoring).toBe(false);

      // Turn back on and verify stopping the mic engine automatically disables monitoring
      expect(await rt.invoke<boolean>("toggle_mic_monitor")).toBe(true);
      await rt.invoke("stop_mic_engine");
      const metersStopped = await rt.invoke<{ running: boolean; monitoring: boolean }>(
        "get_mic_meters"
      );
      expect(metersStopped.running).toBe(false);
      expect(metersStopped.monitoring).toBe(false);
    } finally {
      await rt.invoke("stop_mic_engine");
    }
  });
});

describe("Tray Volume Mixer window & cross-window sync", () => {
  it("emits visibility, navigation, and router-state-updated sync events", async () => {
    const rt = getWebSandboxRuntime();
    const visEvents: boolean[] = [];
    const navEvents: string[] = [];
    const routerEvents: RouterState[] = [];

    const uVis = await rt.listen<boolean>("volume-mixer-visibility", (ev) =>
      visEvents.push(ev.payload)
    );
    const uNav = await rt.listen<string>("navigate-tab", (ev) =>
      navEvents.push(ev.payload)
    );
    const uRouter = await rt.listen<RouterState>("router-state-updated", (ev) =>
      routerEvents.push(ev.payload)
    );

    try {
      await rt.invoke("open_volume_mixer");
      await rt.invoke("hide_volume_mixer");
      await rt.invoke("open_main_router");
      expect(visEvents).toEqual([true, false, false]);
      expect(navEvents).toEqual(["router"]);

      const initial = await rt.invoke<RouterState>("get_router_state_instant");
      const strip0 = initial.strips[0];
      await rt.invoke("update_router_strip", {
        strip: { ...strip0, monitor_volume: 0.42 },
        persist: false,
      });
      expect(routerEvents.length).toBeGreaterThanOrEqual(1);
      expect(routerEvents[routerEvents.length - 1].strips[0].monitor_volume).toBeCloseTo(
        0.42,
        4
      );
    } finally {
      uVis();
      uNav();
      uRouter();
    }
  });
});

describe("Stream chat alerts & multi-platform emojis/emotes", () => {
  it("parses Twitch bits, native emotes with Unicode emoji offsets, and USERNOTICE subs/gifts/raids", () => {
    const bitsLine =
      "@badges=subscriber/6;bits=500;color=#A855F7;display-name=Ace;emotes=25:10-14;id=b-1 :ace!ace@ace.tmi.twitch.tv PRIVMSG #demo :Cheer500 🔥Kappa";
    const bitsMsg = parseTwitchIrcLine(bitsLine);
    expect(bitsMsg?.event_type).toBe("bits");
    expect(bitsMsg?.event_label).toBe("CHEER • 500 BITS");
    expect(bitsMsg?.emotes).toEqual([
      {
        code: "Kappa",
        url: "https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/2.0",
      },
    ]);

    const resubLine =
      "@badges=subscriber/12;color=#00FF00;display-name=LoyalFan;id=r-1;msg-id=resub;msg-param-cumulative-months=12;system-msg=LoyalFan\\ssubscribed\\sfor\\s12\\smonths! :tmi.twitch.tv USERNOTICE #demo :Great stream! 🎉";
    const resub = parseTwitchIrcLine(resubLine);
    expect(resub?.event_type).toBe("sub");
    expect(resub?.event_label).toBe("RESUB • 12 MO");
    expect(resub?.text).toBe("Great stream! 🎉");

    const giftLine =
      "@display-name=GifterPro;id=g-1;msg-id=submysterygift;msg-param-mass-gift-count=5 :tmi.twitch.tv USERNOTICE #demo";
    const gift = parseTwitchIrcLine(giftLine);
    expect(gift?.event_type).toBe("gift_sub");
    expect(gift?.event_label).toBe("GIFTED 5 SUBS");

    const raidLine =
      "@display-name=RaiderTV;id=rd-1;msg-id=raid;msg-param-viewerCount=64;system-msg=64\\sraiders\\sfrom\\sRaiderTV\\shave\\sjoined! :tmi.twitch.tv USERNOTICE #demo";
    const raid = parseTwitchIrcLine(raidLine);
    expect(raid?.event_type).toBe("raid");
    expect(raid?.event_label).toBe("RAID • 64 VIEWERS");
    expect(raid?.text).toBe("64 raiders from RaiderTV have joined!");
  });

  it("parses Kick adjacent emotes, subscriptions, gifted subs, and hosts", () => {
    const chat = parseKickPusherEvent({
      event: "App\\Events\\ChatMessageEvent",
      data: JSON.stringify({
        id: "k-1",
        content: "insane [emote:37226:KEKW][emote:37226:KEKW] 🔥",
        sender: { username: "KickFan", identity: { color: "#53FC18", badges: [{ type: "vip" }] } },
      }),
    });
    expect(chat?.text).toBe("insane KEKW KEKW 🔥");
    expect(chat?.emotes).toEqual([
      { code: "KEKW", url: "https://files.kick.com/emotes/37226/fullsize" },
    ]);
    expect(chat?.badges).toContain("vip");

    const sub = parseKickPusherEvent({
      event: "App\\Events\\SubscriptionEvent",
      data: JSON.stringify({ username: "NewKickSub", months: 3 }),
    });
    expect(sub?.event_type).toBe("sub");
    expect(sub?.event_label).toBe("KICK RESUB • 3 MO");

    const gift = parseKickPusherEvent({
      event: "App\\Events\\GiftedSubscriptionsEvent",
      data: JSON.stringify({ gifter_username: "Generous", gifted_usernames: ["a", "b"] }),
    });
    expect(gift?.event_type).toBe("gift_sub");
    expect(gift?.event_label).toBe("GIFTED 2 SUBS");

    const host = parseKickPusherEvent({
      event: "App\\Events\\StreamHostEvent",
      data: JSON.stringify({ host_username: "HostFriend", number_viewers: 30 }),
    });
    expect(host?.event_type).toBe("raid");
    expect(host?.event_label).toBe("HOST • 30 VIEWERS");
  });

  it("tokenizes adjacent YouTube custom emotes, Kick inline emotes, Super Stickers, and blocks untrusted URLs", () => {
    expect(isSafeEmoteUrl("https://yt3.ggpht.com/abc=w48-h48")).toBe(
      "https://yt3.ggpht.com/abc=w48-h48"
    );
    expect(isSafeEmoteUrl("//lh3.googleusercontent.com/sticker1")).toBe(
      "https://lh3.googleusercontent.com/sticker1"
    );
    expect(isSafeEmoteUrl("https://evil.example/x.png")).toBeNull();
    expect(isSafeEmoteUrl("javascript:alert(1)")).toBeNull();

    const ytSegs = tokenizeTextWithEmotes("GG 🔥 :yt_a::yt_b:", [
      { code: ":yt_a:", url: "https://yt3.ggpht.com/a.png" },
      { code: ":yt_b:", url: "https://yt3.ggpht.com/b.png" },
      { code: ":evil:", url: "https://evil.example/evil.png" },
    ]);
    expect(ytSegs.filter((s) => s.type === "emote").map((s) => s.value)).toEqual([
      ":yt_a:",
      ":yt_b:",
    ]);
    expect(ytSegs[0]).toEqual({ type: "text", value: "GG 🔥 " });

    const kickSegs = tokenizeTextWithEmotes("wow [emote:37226:KEKW][emote:123:Pog]");
    expect(kickSegs.filter((s) => s.type === "emote").map((s) => s.url)).toEqual([
      "https://files.kick.com/emotes/37226/fullsize",
      "https://files.kick.com/emotes/123/fullsize",
    ]);

    const stickerSegs = tokenizeTextWithEmotes(":super_sticker:", [
      { code: ":super_sticker:", url: "https://lh3.googleusercontent.com/s1", is_sticker: true },
    ]);
    expect(stickerSegs).toEqual([
      {
        type: "emote",
        value: ":super_sticker:",
        url: "https://lh3.googleusercontent.com/s1",
        isSticker: true,
      },
    ]);
  });

  it("highlights stream alerts for chimes/TTS and prevents caps/command filters from swallowing them", () => {
    const cfg = makeChatCfg();
    const alertMsg = makeMsg({
      text: "LETS GOOOOOO SUB HYPE!!!",
      event_type: "sub",
      event_label: "NEW SUB",
    });
    expect(isChatAlertEvent(alertMsg)).toBe(true);
    expect(isDirectMentionOrSuperChat(alertMsg, "AlexStream")).toBe(true);
    expect(getChatEventVisual(alertMsg)?.label).toBe("NEW SUB");
    expect(isChatMessageBlocked(alertMsg, cfg)).toBe(false);

    // Explicit blocked words still protect the streamer even inside alerts
    const abusiveAlert = makeMsg({
      text: "contains badword here",
      event_type: "superchat",
      event_label: "SUPER CHAT • $5.00",
    });
    expect(isChatMessageBlocked(abusiveAlert, cfg)).toBe(true);
  });
});

describe("EQ biquad DSP parity (eqMath)", () => {
  const makeBand = (overrides: Partial<EqFilterBand>): EqFilterBand => ({
    index: 1,
    enabled: true,
    filter_type: "peaking",
    frequency: 1000,
    gain: 0,
    q: 0.707,
    ...overrides,
  });

  it("matches Rust DSP Q-based lowShelf and highShelf magnitude response accurately", () => {
    const lowShelf = makeBand({
      filter_type: "lowShelving",
      frequency: 200,
      gain: 6,
      q: 0.707,
    });
    expect(biquadMagDb(lowShelf, 25)).toBeCloseTo(6.0, 0);
    expect(biquadMagDb(lowShelf, 200)).toBeCloseTo(3.0, 0);
    expect(Math.abs(biquadMagDb(lowShelf, 10000))).toBeLessThan(0.1);

    const highShelf = makeBand({
      filter_type: "highShelving",
      frequency: 4000,
      gain: -6,
      q: 0.707,
    });
    expect(Math.abs(biquadMagDb(highShelf, 80))).toBeLessThan(0.1);
    expect(biquadMagDb(highShelf, 4000)).toBeCloseTo(-3.0, 0);
    expect(biquadMagDb(highShelf, 18000)).toBeLessThan(-5.5);
  });

  it("handles peaking, highPass, disabled bands, and non-finite inputs safely", () => {
    const peak = makeBand({ filter_type: "peaking", frequency: 1000, gain: 4.5, q: 1.4 });
    expect(biquadMagDb(peak, 1000)).toBeCloseTo(4.5, 1);
    expect(Math.abs(biquadMagDb(peak, 50))).toBeLessThan(0.2);

    const hpf = makeBand({ filter_type: "highPass", frequency: 120, gain: 0, q: 0.707 });
    expect(biquadMagDb(hpf, 30)).toBeLessThan(-20);
    expect(Math.abs(biquadMagDb(hpf, 4000))).toBeLessThan(0.1);

    expect(biquadMagDb(makeBand({ enabled: false, gain: 12 }), 1000)).toBe(0);
    expect(biquadMagDb(makeBand({ frequency: Number.NaN, gain: Number.POSITIVE_INFINITY }), 1000)).toBe(0);
    expect(biquadMagDb(peak, 0)).toBe(0);
  });
});

describe("Audit regression guards", () => {
  it("unescapes IRCv3 display names and gift recipients in Twitch IRC lines", () => {
    const priv = parseTwitchIrcLine(
      "@display-name=Cool\\sViewer\\:1;id=esc-1 :cool!cool@cool.tmi.twitch.tv PRIVMSG #demo :hello!"
    );
    expect(priv?.author).toBe("Cool Viewer;1");

    const gift = parseTwitchIrcLine(
      "@display-name=Gift\\sBoss;id=esc-2;msg-id=subgift;msg-param-recipient-display-name=Lucky\\sFan :tmi.twitch.tv USERNOTICE #demo"
    );
    expect(gift?.author).toBe("Gift Boss");
    expect(gift?.text).toBe("gifted a subscription to Lucky Fan!");
  });

  it("resumes a suspended AudioContext before playing headphone chimes", async () => {
    const startSpy = vi.fn();
    const stopSpy = vi.fn();
    class FakeAudioContext {
      state: AudioContextState = "suspended";
      currentTime = 0;
      destination = {};
      resume = vi.fn(async () => {
        this.state = "running";
      });
      createOscillator = vi.fn(() => ({
        type: "sine",
        frequency: { setValueAtTime: vi.fn(), exponentialRampToValueAtTime: vi.fn() },
        connect: vi.fn(),
        start: startSpy,
        stop: stopSpy,
      }));
      createBiquadFilter = vi.fn(() => ({
        type: "lowpass",
        frequency: { setValueAtTime: vi.fn() },
        connect: vi.fn(),
      }));
      createGain = vi.fn(() => ({
        gain: {
          setValueAtTime: vi.fn(),
          linearRampToValueAtTime: vi.fn(),
          exponentialRampToValueAtTime: vi.fn(),
        },
        connect: vi.fn(),
      }));
    }
    vi.stubGlobal("AudioContext", FakeAudioContext);

    playHeadphoneChime("crystal_tick", 0.5, "twitch");
    await Promise.resolve();
    await Promise.resolve();
    expect(startSpy).toHaveBeenCalledTimes(1);
    expect(stopSpy).toHaveBeenCalledTimes(1);
  });

  it("preserves explicit Browser Link Only (empty stream cable) across router refreshes", async () => {
    const rt = getWebSandboxRuntime();
    const before = await rt.invoke<RouterState>("refresh_audio_router");
    try {
      const disabled = await rt.invoke<RouterState>("set_router_stream_cable", {
        deviceName: "",
        customLabel: "Stream Mix",
      });
      expect(disabled.stream_output_device).toBe("");
      expect(disabled.stream_cable_active).toBe(false);

      const refreshed = await rt.invoke<RouterState>("refresh_audio_router");
      expect(refreshed.stream_output_device).toBe("");
      expect(refreshed.stream_cable_active).toBe(false);
    } finally {
      await rt.invoke("set_router_stream_cable", {
        deviceName: before.stream_output_device,
        customLabel: before.custom_cable_label,
      });
    }
  });

  it("matches @mentions for punctuation-ending and Unicode handles without badge-spoofing alerts", () => {
    expect(
      isDirectMentionOrSuperChat(makeMsg({ text: "yo @Alex.! nice play" }), "Alex.")
    ).toBe(true);
    expect(
      isDirectMentionOrSuperChat(makeMsg({ text: "hey @Alex." }), "Alex.")
    ).toBe(true);
    expect(
      isDirectMentionOrSuperChat(makeMsg({ text: "こんにちは @配信者 さん" }), "配信者")
    ).toBe(true);
    // Permanent loyalty/role badges on normal messages must not spoof alerts
    const normalBadgeMsg = makeMsg({ text: "regular message", badges: ["bits", "member", "sub"] });
    expect(isChatAlertEvent(normalBadgeMsg)).toBe(false);
    expect(isDirectMentionOrSuperChat(normalBadgeMsg, "AlexStream")).toBe(false);
  });

  it("blocks cross-platform Kick [emote:id:name] tag injection on Twitch and YouTube messages", () => {
    const twitchSegs = tokenizeTextWithEmotes("hi [emote:37226:KEKW]", undefined, "twitch");
    expect(twitchSegs.some((s) => s.type === "emote")).toBe(false);

    const ytSegs = tokenizeTextWithEmotes("hi [emote:37226:KEKW]", undefined, "yt-h");
    expect(ytSegs.some((s) => s.type === "emote")).toBe(false);

    const kickSegs = tokenizeTextWithEmotes("hi [emote:37226:KEKW]", undefined, "kick");
    expect(kickSegs.filter((s) => s.type === "emote").map((s) => s.value)).toEqual(["KEKW"]);
  });

  it("defers speechSynthesis.speak after cancel during backlog flush so WebView2 does not drop TTS", () => {
    vi.useFakeTimers();
    try {
      const events: string[] = [];
      class FakeUtterance {
        text: string;
        volume = 1;
        rate = 1;
        pitch = 1;
        voice: SpeechSynthesisVoice | null = null;
        onend: (() => void) | null = null;
        onerror: (() => void) | null = null;
        constructor(t: string) {
          this.text = t;
        }
      }
      const fakeSynth = {
        speaking: true,
        pending: false,
        getVoices: () => [],
        addEventListener: vi.fn(),
        cancel: vi.fn(() => {
          events.push("cancel");
        }),
        speak: vi.fn((u: FakeUtterance) => {
          events.push(`speak:${u.text}`);
        }),
      };
      vi.stubGlobal("SpeechSynthesisUtterance", FakeUtterance);
      vi.stubGlobal("window", { speechSynthesis: fakeSynth });

      const cfg = makeChatCfg({ tts_enabled: true, tts_mode: "all", tts_read_author: false });
      stopWhisperTts();
      events.length = 0;

      speakPrivateWhisperTts(makeMsg({ id: "t1", text: "first" }), cfg);
      speakPrivateWhisperTts(makeMsg({ id: "t2", text: "second" }), cfg);
      // Third message triggers backlog cancel (>= 2 active utterances)
      speakPrivateWhisperTts(makeMsg({ id: "t3", text: "third" }), cfg);

      // Immediately after cancel, third utterance should be deferred (not synchronously spoken on same tick)
      expect(events).toEqual(["speak:first", "speak:second", "cancel"]);

      vi.advanceTimersByTime(60);
      expect(events).toEqual(["speak:first", "speak:second", "cancel", "speak:third"]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("provisions and renames Global Mic virtual cable independently from Stream Audio cable", async () => {
    const rt = getWebSandboxRuntime();
    const [, outputsAfterInstall] = await rt.invoke<
      [Array<{ name: string }>, Array<{ name: string }>]
    >("install_bundled_mic_driver", { customName: "Global Mic" });
    expect(outputsAfterInstall.some((d) => d.name === "Global Mic (Streamer Kit Mic)")).toBe(true);

    const renameMsg = await rt.invoke<string>("rename_mic_cable_windows", {
      selectedDeviceName: "Global Mic (Streamer Kit Mic)",
      newCustomName: "Studio Mic",
    });
    expect(renameMsg).toContain("Studio Mic (Streamer Kit Mic)");

    const routerState = await rt.invoke<RouterState>("refresh_audio_router");
    const micOpt = routerState.cable_options.find(
      (o) => o.cpal_name === "Studio Mic (Streamer Kit Mic)"
    );
    expect(micOpt?.is_mic_cable).toBe(true);
    expect(micOpt?.is_recommended_cable).toBe(false);

    // Stream Audio cable remains separate and unaffected by Global Mic rename
    const streamOpt = routerState.cable_options.find((o) => !o.is_mic_cable && !o.is_headset);
    expect(streamOpt).toBeTruthy();
    expect(streamOpt?.cpal_name).not.toContain("Streamer Kit Mic");
  });

  it("handles repaint_chat_overlay IPC cleanly in WebSandboxRuntime", async () => {
    const rt = getWebSandboxRuntime();
    await expect(rt.invoke("repaint_chat_overlay")).resolves.toBeUndefined();
  });
});





