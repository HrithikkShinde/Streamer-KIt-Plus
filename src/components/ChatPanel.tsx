import { useEffect, useRef, useState } from "react";
import { isInteractiveRuntime, safeInvoke as invoke, safeListen as listen } from "../utils/tauriBridge";
import {
  Eye,
  EyeOff,
  Lock,
  Unlock,
  Copy,
  Check,
  Bell,
  Send,
  Plug,
  Unplug,
  ShieldCheck,
  Headphones,
  Volume2,
  VolumeX,
  Info,
  Sparkles,
  Trash2,
  ShieldAlert,
  Ban,
  Pause,
  ArrowDown,
  Radio,
  Clock,
} from "lucide-react";
import type { ChatConfig, ChatMessage, ChatOverlayState, ChatStatus } from "../types";
import {
  ensureReadableAuthorColor,
  isDirectMentionOrSuperChat,
  playHeadphoneChime,
  speakPrivateWhisperTts,
  stopWhisperTts,
} from "../utils/chatAudio";
import { getChatEventVisual } from "../utils/chatEvents";
import { preloadGlobalEmotes, renderTextWithEmotes, useEmotesVersion } from "../utils/emotes";

type SettingsSection = "channels" | "hud" | "audio" | "filters";

function InfoBadge({
  title,
  summary,
  tip,
}: {
  title: string;
  summary: string;
  tip?: string;
}) {
  const [open, setOpen] = useState(false);
  return (
    <span
      className="relative inline-flex items-center ml-1 align-middle"
      onMouseEnter={() => setOpen(true)}
      onMouseLeave={() => setOpen(false)}
    >
      <button
        type="button"
        onClick={(e) => {
          e.preventDefault();
          e.stopPropagation();
          setOpen((v) => !v);
        }}
        className="text-zinc-500 hover:text-indigo-300 transition focus:outline-none"
        aria-label={`Info about ${title}`}
      >
        <Info className="w-3.5 h-3.5" />
      </button>
      {open && (
        <div className="absolute bottom-full left-1/2 -translate-x-1/2 mb-2 w-60 p-2.5 rounded-xl bg-zinc-950 border border-indigo-500/35 shadow-2xl z-50 text-left pointer-events-none">
          <div className="text-[11px] font-bold text-indigo-300 mb-0.5">{title}</div>
          <p className="text-[11px] leading-relaxed text-zinc-300 font-normal">{summary}</p>
          {tip && (
            <div className="mt-1.5 pt-1 border-t border-white/10 text-[10px] font-semibold text-emerald-300">
              {tip}
            </div>
          )}
        </div>
      )}
    </span>
  );
}

const DEFAULT_CFG: ChatConfig = {
  twitch_channel: "",
  yt_horizontal_url: "",
  yt_vertical_url: "",
  kick_channel: "",
  kick_chatroom_id: "",
  streamer_name: "",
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
  filter_hide_commands: false,
  filter_block_links: false,
  filter_block_caps: false,
  filter_blocked_words: "",
  filter_blocked_users: "",
};

const FADE_PRESETS: { label: string; secs: number }[] = [
  { label: "5s", secs: 5 },
  { label: "10s", secs: 10 },
  { label: "20s", secs: 20 },
  { label: "30s", secs: 30 },
  { label: "60s", secs: 60 },
  { label: "Always On", secs: 0 },
];

export default function ChatPanel() {
  const [section, setSection] = useState<SettingsSection>("channels");
  useEmotesVersion();
  const [config, setConfig] = useState<ChatConfig>(DEFAULT_CFG);
  const [status, setStatus] = useState<ChatStatus>({
    twitch_connected: false,
    yt_h_connected: false,
    yt_v_connected: false,
    kick_connected: false,
  });
  const [overlayState, setOverlayState] = useState<ChatOverlayState>({
    visible: false,
    clickthrough: true,
    hide_from_capture: true,
    cursor_hovering: false,
    peeking: false,
  });
  const [actionError, setActionError] = useState<string | null>(null);
  const [messages, setMessages] = useState<ChatMessage[]>([]);
  const [pausedByScroll, setPausedByScroll] = useState(false);
  const [unreadCount, setUnreadCount] = useState(0);
  const [obsUrl, setObsUrl] = useState("http://127.0.0.1:17890/overlay/chat");
  const [copied, setCopied] = useState(false);
  const feedContainerRef = useRef<HTMLDivElement>(null);
  const atBottomRef = useRef<boolean>(true);
  const saveTimerRef = useRef<number | null>(null);
  const pendingConfigRef = useRef<ChatConfig | null>(null);
  const configRef = useRef<ChatConfig>(DEFAULT_CFG);
  const copyTimerRef = useRef<number | null>(null);

  const inDesktopRuntime = isInteractiveRuntime();

  useEffect(() => {
    let cancelled = false;
    preloadGlobalEmotes();
    if (!inDesktopRuntime) return;
    invoke<ChatConfig>("get_chat_config")
      .then((c) => {
        if (!cancelled) {
          configRef.current = c;
          setConfig(c);
        }
      })
      .catch(() => {});
    invoke<ChatStatus>("get_chat_status")
      .then((s) => {
        if (!cancelled) setStatus(s);
      })
      .catch(() => {});
    invoke<ChatOverlayState>("get_chat_overlay_state")
      .then((ov) => {
        if (!cancelled) setOverlayState(ov);
      })
      .catch(() => {});
    invoke<ChatMessage[]>("get_recent_chat_messages")
      .then((recent) => {
        if (cancelled) return;
        setMessages((prev) => {
          const seen = new Set(prev.map((m) => m.id));
          const merged = [...prev];
          for (const m of recent) {
            if (!seen.has(m.id)) {
              seen.add(m.id);
              merged.push(m);
            }
          }
          return merged.slice(-60);
        });
      })
      .catch(() => {});
    invoke<[string, string]>("get_overlay_urls")
      .then(([chatUrl]) => {
        if (!cancelled) setObsUrl(chatUrl);
      })
      .catch(() => {});

    const unlistenMsg = listen<ChatMessage>("chat-message", (ev) => {
      if (cancelled) return;
      setMessages((prev) => {
        if (prev.some((x) => x.id === ev.payload.id)) return prev;
        if (!atBottomRef.current) {
          return prev.length >= 400 ? [...prev.slice(-399), ev.payload] : [...prev, ev.payload];
        }
        return [...prev.slice(-59), ev.payload];
      });
      if (!atBottomRef.current) {
        setUnreadCount((n) => n + 1);
      }
    });

    const unlistenClear = listen("chat-cleared", () => {
      if (!cancelled) {
        setMessages([]);
        setPausedByScroll(false);
        setUnreadCount(0);
        atBottomRef.current = true;
      }
    });

    const unlistenOv = listen<ChatOverlayState>("chat-overlay-state", (ev) => {
      if (!cancelled) setOverlayState(ev.payload);
    });

    const unlistenCfg = listen<ChatConfig>("chat-config-updated", (ev) => {
      if (!cancelled && saveTimerRef.current === null) {
        configRef.current = ev.payload;
        setConfig(ev.payload);
      }
    });

    let statusInFlight = false;
    const timer = setInterval(() => {
      if (cancelled || statusInFlight) return;
      if (typeof document !== "undefined" && document.hidden) return;
      statusInFlight = true;
      invoke<ChatStatus>("get_chat_status")
        .then((s) => {
          if (!cancelled) setStatus(s);
        })
        .catch(() => {})
        .finally(() => {
          statusInFlight = false;
        });
    }, 2000);

    return () => {
      cancelled = true;
      unlistenMsg.then((f) => f()).catch(() => {});
      unlistenClear.then((f) => f()).catch(() => {});
      unlistenOv.then((f) => f()).catch(() => {});
      unlistenCfg.then((f) => f()).catch(() => {});
      clearInterval(timer);
      if (saveTimerRef.current !== null) {
        clearTimeout(saveTimerRef.current);
        saveTimerRef.current = null;
        if (pendingConfigRef.current) {
          invoke<ChatConfig>("update_chat_config", { config: pendingConfigRef.current }).catch(
            () => {}
          );
          pendingConfigRef.current = null;
        }
      }
      if (copyTimerRef.current !== null) {
        clearTimeout(copyTimerRef.current);
        copyTimerRef.current = null;
      }
    };
  }, [inDesktopRuntime]);

  useEffect(() => {
    if (atBottomRef.current && feedContainerRef.current) {
      feedContainerRef.current.scrollTop = feedContainerRef.current.scrollHeight;
    }
  }, [messages]);

  const handleFeedScroll = () => {
    const el = feedContainerRef.current;
    if (!el) return;
    const distFromBottom = el.scrollHeight - el.scrollTop - el.clientHeight;
    const atBottom = distFromBottom <= 36;
    atBottomRef.current = atBottom;
    if (atBottom) {
      if (pausedByScroll) {
        setPausedByScroll(false);
        setUnreadCount(0);
        setMessages((prev) => (prev.length > 60 ? prev.slice(-60) : prev));
      }
    } else if (!pausedByScroll) {
      setPausedByScroll(true);
    }
  };

  const resumeLiveScroll = () => {
    atBottomRef.current = true;
    setPausedByScroll(false);
    setUnreadCount(0);
    setMessages((prev) => (prev.length > 60 ? prev.slice(-60) : prev));
    requestAnimationFrame(() => {
      if (feedContainerRef.current) {
        feedContainerRef.current.scrollTop = feedContainerRef.current.scrollHeight;
      }
    });
  };

  const patchConfig = (partial: Partial<ChatConfig>) => {
    const next = { ...configRef.current, ...partial };
    configRef.current = next;
    setConfig(next);
    pendingConfigRef.current = next;
    if (saveTimerRef.current !== null) {
      clearTimeout(saveTimerRef.current);
    }
    saveTimerRef.current = window.setTimeout(() => {
      saveTimerRef.current = null;
      const toSave = pendingConfigRef.current;
      pendingConfigRef.current = null;
      if (toSave) {
        invoke<ChatConfig>("update_chat_config", { config: toSave }).catch(() => {});
      }
    }, 250);
  };

  const handleConnect = async () => {
    const latest = pendingConfigRef.current ?? configRef.current;
    if (saveTimerRef.current !== null) {
      clearTimeout(saveTimerRef.current);
      saveTimerRef.current = null;
      pendingConfigRef.current = null;
    }
    setActionError(null);
    try {
      const st = await invoke<ChatStatus>("connect_chats", { config: latest });
      setStatus(st);
    } catch (err) {
      setActionError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleDisconnect = async () => {
    setActionError(null);
    try {
      const st = await invoke<ChatStatus>("disconnect_chats");
      setStatus(st);
    } catch (err) {
      setActionError(err instanceof Error ? err.message : String(err));
    }
  };

  const toggleOverlay = async () => {
    setActionError(null);
    try {
      const next = !overlayState.visible;
      const st = await invoke<ChatOverlayState>("set_chat_overlay_visible", { visible: next });
      setOverlayState(st);
    } catch (err) {
      setActionError(err instanceof Error ? err.message : String(err));
    }
  };

  const toggleClickThrough = async () => {
    setActionError(null);
    try {
      const next = !overlayState.clickthrough;
      const st = await invoke<ChatOverlayState>("set_chat_overlay_clickthrough", {
        clickthrough: next,
      });
      setOverlayState(st);
    } catch (err) {
      setActionError(err instanceof Error ? err.message : String(err));
    }
  };

  const triggerPeek = async () => {
    setActionError(null);
    try {
      const st = await invoke<ChatOverlayState>("trigger_chat_peek");
      setOverlayState(st);
    } catch (err) {
      setActionError(err instanceof Error ? err.message : String(err));
    }
  };

  const copyObsUrl = () => {
    navigator.clipboard
      ?.writeText(obsUrl)
      .then(() => {
        setCopied(true);
        if (copyTimerRef.current !== null) clearTimeout(copyTimerRef.current);
        copyTimerRef.current = window.setTimeout(() => {
          copyTimerRef.current = null;
          setCopied(false);
        }, 1500);
      })
      .catch(() => {});
  };

  const testVoiceNow = () => {
    speakPrivateWhisperTts(
      {
        id: "tts-test",
        platform: "twitch",
        author: "NightOwl",
        color: "#9146FF",
        text: "Yo clean clutch! Only you can hear this whisper in your headphones.",
        badges: ["VIP"],
        timestamp: new Date().toISOString(),
      },
      config,
      true
    );
  };

  const connectedCount =
    Number(status.twitch_connected) +
    Number(status.yt_h_connected) +
    Number(status.yt_v_connected) +
    Number(status.kick_connected);

  return (
    <div className="flex flex-col gap-3.5 h-[calc(100vh-112px)] min-h-[540px]">
      {/* Slim Action Toolbar */}
      <div className="bg-surface-800 border border-white/10 rounded-xl px-4 py-2.5 flex flex-wrap items-center justify-between gap-2.5 shrink-0">
        <div className="flex items-center gap-2.5">
          <span className="text-sm font-bold text-zinc-100">Stream Chat</span>
          <span
            className={`px-2 py-0.5 rounded-full text-[11px] font-semibold ${
              connectedCount > 0
                ? "bg-emerald-500/15 text-emerald-300 border border-emerald-500/30"
                : "bg-surface-700 text-zinc-400"
            }`}
          >
            {connectedCount > 0 ? `${connectedCount} Live` : "Offline"}
          </span>
          {config.hide_from_capture && (
            <span className="hidden sm:inline-flex items-center gap-1 text-[11px] text-emerald-300/90">
              <ShieldCheck className="w-3.5 h-3.5" /> Stream-Invisible
            </span>
          )}
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <button
            type="button"
            onClick={toggleOverlay}
            className={`flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-bold border transition ${
              overlayState.visible
                ? "bg-emerald-600 border-emerald-400 text-white"
                : "bg-surface-700 border-white/10 text-zinc-200 hover:bg-surface-600"
            }`}
          >
            {overlayState.visible ? <Eye className="w-3.5 h-3.5" /> : <EyeOff className="w-3.5 h-3.5" />}
            {overlayState.visible ? "Ghost HUD ON (Alt+G)" : "Show Ghost HUD (Alt+G)"}
          </button>

          <button
            type="button"
            onClick={toggleClickThrough}
            className={`flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-semibold border transition ${
              overlayState.clickthrough
                ? "bg-surface-700 border-white/10 text-zinc-200 hover:bg-surface-600"
                : "bg-amber-500 border-amber-400 text-zinc-950 font-bold"
            }`}
            title="Unlock to drag or resize the HUD zone on screen (Alt+L)"
          >
            {overlayState.clickthrough ? <Lock className="w-3.5 h-3.5 text-emerald-400" /> : <Unlock className="w-3.5 h-3.5" />}
            {overlayState.clickthrough ? "Move / Resize (Alt+L)" : "Done / Lock (Alt+L)"}
          </button>

          <button
            type="button"
            onClick={triggerPeek}
            className={`flex items-center gap-1 px-2.5 py-1.5 rounded-lg text-xs font-semibold border transition ${
              overlayState.peeking
                ? "bg-indigo-600 border-indigo-400 text-white"
                : "bg-surface-700 border-white/10 text-zinc-300 hover:bg-surface-600"
            }`}
            title="Wake up recent chat history for 10 seconds (Alt+C)"
          >
            <Sparkles className="w-3.5 h-3.5 text-indigo-300" />
            Peek (Alt+C)
          </button>

          <button
            type="button"
            onClick={() => {
              setActionError(null);
              invoke("send_test_chat_messages").catch((err) => {
                setActionError(err instanceof Error ? err.message : String(err));
              });
            }}
            className="flex items-center gap-1 px-2.5 py-1.5 rounded-lg text-xs font-semibold bg-indigo-600/85 hover:bg-indigo-500 text-white transition"
          >
            <Send className="w-3 h-3" /> Test
          </button>
        </div>
      </div>

      {actionError && (
        <div className="px-4 py-2 rounded-xl bg-red-500/10 border border-red-500/30 text-xs text-red-200 flex items-center justify-between gap-2 shrink-0">
          <span className="truncate">{actionError}</span>
          <button
            type="button"
            onClick={() => setActionError(null)}
            className="text-red-300 hover:text-white font-semibold shrink-0"
          >
            Dismiss
          </button>
        </div>
      )}

      {/* Clean 2-Column Split: Compact Tabbed Controls (Left) + Full-Height Chat Feed (Right) */}
      <div className="flex-1 min-h-0 grid grid-cols-1 lg:grid-cols-12 gap-3.5">
        {/* Left Column: Segmented Settings Card */}
        <div className="lg:col-span-5 bg-surface-800 border border-white/10 rounded-xl flex flex-col min-h-0 overflow-hidden">
          {/* Segmented Tab Bar */}
          <div className="grid grid-cols-4 gap-1 p-1.5 bg-surface-900/90 border-b border-white/10 shrink-0">
            {[
              { id: "channels" as const, label: "Channels", icon: Radio },
              { id: "hud" as const, label: "Ghost HUD", icon: Eye },
              { id: "audio" as const, label: "Chime & TTS", icon: Headphones },
              { id: "filters" as const, label: "Filters", icon: ShieldAlert },
            ].map((tab) => {
              const Icon = tab.icon;
              const active = section === tab.id;
              return (
                <button
                  key={tab.id}
                  type="button"
                  onClick={() => setSection(tab.id)}
                  className={`flex items-center justify-center gap-1 py-2 px-1.5 rounded-lg text-[11px] font-semibold transition ${
                    active
                      ? "bg-indigo-600 text-white shadow"
                      : "text-zinc-400 hover:text-zinc-200 hover:bg-white/5"
                  }`}
                >
                  <Icon className="w-3.5 h-3.5 shrink-0" />
                  <span className="truncate">{tab.label}</span>
                </button>
              );
            })}
          </div>

          {/* Active Settings Pane */}
          <div className="flex-1 overflow-y-auto p-4 space-y-4">
            {section === "hud" && (
              <>
                {/* Message Display Duration (5s -> 60s -> Any Custom Time!) */}
                <div className="bg-surface-900/70 border border-white/10 rounded-xl p-3.5 space-y-2.5">
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-xs font-bold text-zinc-100 flex items-center gap-1.5">
                      <Clock className="w-3.5 h-3.5 text-indigo-400" />
                      Message Display Time
                      <InfoBadge
                        title="How Long Each Message Stays Visible"
                        summary="Choose 5–60s with the slider/presets, type ANY custom duration in seconds (e.g. 90s, 180s), or set 0 for Always On."
                      />
                    </span>

                    <div className="flex items-center gap-1.5">
                      <input
                        type="number"
                        min={0}
                        max={3600}
                        aria-label="Custom message display seconds"
                        value={config.auto_fade_secs}
                        onChange={(e) => {
                          const v = Math.max(0, Math.min(3600, Math.round(Number(e.target.value) || 0)));
                          patchConfig({ auto_fade_secs: v });
                        }}
                        className="w-16 bg-surface-800 border border-white/15 rounded-md px-2 py-1 text-xs font-mono text-right text-indigo-300"
                      />
                      <span className="text-[11px] text-zinc-400">
                        {config.auto_fade_secs === 0 ? "(∞)" : "sec"}
                      </span>
                    </div>
                  </div>

                  {/* Slider 5s - 60s */}
                  <div className="flex items-center gap-2.5">
                    <span className="text-[10px] font-mono text-zinc-500">5s</span>
                    <input
                      type="range"
                      min={5}
                      max={60}
                      step={1}
                      value={config.auto_fade_secs === 0 ? 60 : Math.min(60, Math.max(5, config.auto_fade_secs))}
                      onChange={(e) => patchConfig({ auto_fade_secs: Number(e.target.value) })}
                      className="flex-1 accent-indigo-500"
                    />
                    <span className="text-[10px] font-mono text-zinc-500">60s</span>
                  </div>

                  {/* Quick Presets */}
                  <div className="flex flex-wrap gap-1.5 pt-0.5">
                    {FADE_PRESETS.map((p) => {
                      const active = config.auto_fade_secs === p.secs;
                      return (
                        <button
                          key={p.label}
                          type="button"
                          onClick={() => patchConfig({ auto_fade_secs: p.secs })}
                          className={`px-2.5 py-1 rounded-md text-[11px] font-semibold border transition ${
                            active
                              ? "bg-indigo-600/30 border-indigo-400 text-indigo-200"
                              : "bg-surface-800 border-white/10 text-zinc-400 hover:text-zinc-200"
                          }`}
                        >
                          {p.label}
                        </button>
                      );
                    })}
                  </div>
                </div>

                {/* Style + Compact Sliders */}
                <div className="space-y-3">
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-xs font-medium text-zinc-300">HUD Style</span>
                    <div className="flex gap-1 bg-surface-900 p-1 rounded-lg border border-white/10">
                      <button
                        type="button"
                        onClick={() => patchConfig({ hud_theme: "minimal" })}
                        className={`px-2.5 py-1 rounded-md text-xs font-semibold transition ${
                          config.hud_theme !== "glass"
                            ? "bg-indigo-600 text-white"
                            : "text-zinc-400 hover:text-zinc-200"
                        }`}
                      >
                        Outlined Text
                      </button>
                      <button
                        type="button"
                        onClick={() => patchConfig({ hud_theme: "glass" })}
                        className={`px-2.5 py-1 rounded-md text-xs font-semibold transition ${
                          config.hud_theme === "glass"
                            ? "bg-indigo-600 text-white"
                            : "text-zinc-400 hover:text-zinc-200"
                        }`}
                      >
                        Dark Pills
                      </button>
                    </div>
                  </div>

                  <div className="grid grid-cols-3 gap-2.5">
                    <div className="bg-surface-900/60 border border-white/5 rounded-lg p-2.5">
                      <div className="flex justify-between text-[11px] mb-1">
                        <span className="text-zinc-400">Opacity</span>
                        <span className="font-mono text-zinc-200">
                          {Math.round(config.opacity * 100)}%
                        </span>
                      </div>
                      <input
                        type="range"
                        min={0.25}
                        max={1.0}
                        step={0.05}
                        value={config.opacity}
                        onChange={(e) => patchConfig({ opacity: Number(e.target.value) })}
                        className="w-full accent-indigo-500"
                      />
                    </div>

                    <div className="bg-surface-900/60 border border-white/5 rounded-lg p-2.5">
                      <div className="flex justify-between text-[11px] mb-1">
                        <span className="text-zinc-400">Size</span>
                        <span className="font-mono text-zinc-200">{config.font_size}px</span>
                      </div>
                      <input
                        type="range"
                        min={11}
                        max={22}
                        step={1}
                        value={config.font_size}
                        onChange={(e) => patchConfig({ font_size: Number(e.target.value) })}
                        className="w-full accent-indigo-500"
                      />
                    </div>

                    <div className="bg-surface-900/60 border border-white/5 rounded-lg p-2.5">
                      <div className="flex justify-between text-[11px] mb-1">
                        <span className="text-zinc-400">Max Lines</span>
                        <span className="font-mono text-zinc-200">{config.max_messages}</span>
                      </div>
                      <input
                        type="range"
                        min={3}
                        max={20}
                        step={1}
                        value={config.max_messages}
                        onChange={(e) => patchConfig({ max_messages: Number(e.target.value) })}
                        className="w-full accent-indigo-500"
                      />
                    </div>
                  </div>
                </div>

                {/* Compact Behavior Toggles */}
                <div className="space-y-2 pt-1">
                  <label className="flex items-center justify-between px-3 py-2 rounded-lg bg-surface-900/60 border border-white/5 cursor-pointer text-xs">
                    <span className="text-zinc-200">
                      Invisible to Meld / OBS Capture
                      <InfoBadge
                        title="Stream-Invisible (WDA_EXCLUDEFROMCAPTURE)"
                        summary="Visible on your physical monitor, 100% invisible to Meld Studio, OBS Display Capture, and Discord screen-shares on Windows. On Linux Wayland, use OBS Window/Game Capture or the built-in OBS Browser Source to keep chat off-stream."
                      />
                    </span>
                    <input
                      type="checkbox"
                      checked={config.hide_from_capture}
                      onChange={(e) => patchConfig({ hide_from_capture: e.target.checked })}
                      className="w-4 h-4 accent-emerald-500 rounded"
                    />
                  </label>

                  <label className="flex items-center justify-between px-3 py-2 rounded-lg bg-surface-900/60 border border-white/5 cursor-pointer text-xs">
                    <span className="text-zinc-200">
                      Cursor-Hover Auto-Dodge
                      <InfoBadge
                        title="Mouse-Proximity Dodge"
                        summary="Smoothly drops HUD opacity to 6% whenever your mouse cursor enters the chat area while locked."
                      />
                    </span>
                    <input
                      type="checkbox"
                      checked={config.mouse_dodge_enabled}
                      onChange={(e) => patchConfig({ mouse_dodge_enabled: e.target.checked })}
                      className="w-4 h-4 accent-indigo-500 rounded"
                    />
                  </label>

                  <label className="flex items-center justify-between px-3 py-2 rounded-lg bg-surface-900/60 border border-white/5 cursor-pointer text-xs">
                    <span className="text-zinc-200">
                      Global Hotkeys (<code className="text-zinc-400">Alt+G / L / C / M</code>)
                    </span>
                    <input
                      type="checkbox"
                      checked={config.hotkeys_enabled}
                      onChange={(e) => patchConfig({ hotkeys_enabled: e.target.checked })}
                      className="w-4 h-4 accent-amber-500 rounded"
                    />
                  </label>
                </div>
              </>
            )}

            {section === "channels" && (
              <div className="space-y-3">
                <div>
                  <label className="flex items-center justify-between text-xs text-zinc-400 mb-1">
                    <span>Twitch Channel</span>
                    <span className={status.twitch_connected ? "text-emerald-400 font-semibold" : "text-zinc-500"}>
                      {status.twitch_connected ? "● Live" : "○"}
                    </span>
                  </label>
                  <input
                    type="text"
                    placeholder="e.g. shroud or twitch.tv/shroud"
                    value={config.twitch_channel}
                    onChange={(e) => patchConfig({ twitch_channel: e.target.value })}
                    className="w-full bg-surface-900 border border-white/10 rounded-lg px-3 py-1.5 text-xs"
                  />
                </div>

                <div>
                  <label className="flex items-center justify-between text-xs text-zinc-400 mb-1">
                    <span>YouTube Horizontal (@Handle or Video URL)</span>
                    <span className={status.yt_h_connected ? "text-emerald-400 font-semibold" : "text-zinc-500"}>
                      {status.yt_h_connected ? "● Live" : "○"}
                    </span>
                  </label>
                  <input
                    type="text"
                    placeholder="e.g. @ChannelName or watch?v=..."
                    value={config.yt_horizontal_url}
                    onChange={(e) => patchConfig({ yt_horizontal_url: e.target.value })}
                    className="w-full bg-surface-900 border border-white/10 rounded-lg px-3 py-1.5 text-xs"
                  />
                </div>

                <div>
                  <label className="flex items-center justify-between text-xs text-zinc-400 mb-1">
                    <span>YouTube Vertical / Shorts URL</span>
                    <span className={status.yt_v_connected ? "text-emerald-400 font-semibold" : "text-zinc-500"}>
                      {status.yt_v_connected ? "● Live" : "○"}
                    </span>
                  </label>
                  <input
                    type="text"
                    placeholder="https://youtube.com/live/..."
                    value={config.yt_vertical_url}
                    onChange={(e) => patchConfig({ yt_vertical_url: e.target.value })}
                    className="w-full bg-surface-900 border border-white/10 rounded-lg px-3 py-1.5 text-xs"
                  />
                </div>

                <div className="grid grid-cols-2 gap-2">
                  <div>
                    <label className="flex items-center justify-between text-xs text-zinc-400 mb-1">
                      <span>Kick Channel</span>
                      <span className={status.kick_connected ? "text-emerald-400 font-semibold" : "text-zinc-500"}>
                        {status.kick_connected ? "● Live" : "○"}
                      </span>
                    </label>
                    <input
                      type="text"
                      placeholder="e.g. xqc"
                      value={config.kick_channel}
                      onChange={(e) => patchConfig({ kick_channel: e.target.value })}
                      className="w-full bg-surface-900 border border-white/10 rounded-lg px-3 py-1.5 text-xs"
                    />
                  </div>
                  <div>
                    <label className="block text-xs text-zinc-400 mb-1">Kick ID (opt)</label>
                    <input
                      type="text"
                      placeholder="Auto"
                      value={config.kick_chatroom_id}
                      onChange={(e) => patchConfig({ kick_chatroom_id: e.target.value })}
                      className="w-full bg-surface-900 border border-white/10 rounded-lg px-3 py-1.5 text-xs"
                    />
                  </div>
                </div>

                <div>
                  <label className="block text-xs text-zinc-400 mb-1">
                    Your @Handle (for @Mention Highlights)
                  </label>
                  <input
                    type="text"
                    placeholder="e.g. StreamerName"
                    value={config.streamer_name}
                    onChange={(e) => patchConfig({ streamer_name: e.target.value })}
                    className="w-full bg-surface-900 border border-white/10 rounded-lg px-3 py-1.5 text-xs"
                  />
                </div>

                {status.last_error && (
                  <div className="text-xs text-amber-300 bg-amber-500/10 border border-amber-500/25 rounded-lg px-3 py-2">
                    {status.last_error}
                  </div>
                )}

                <div className="flex gap-2 pt-1">
                  <button
                    type="button"
                    onClick={handleConnect}
                    className="flex-1 flex items-center justify-center gap-1.5 py-2 rounded-lg bg-indigo-600 hover:bg-indigo-500 text-xs font-bold text-white transition"
                  >
                    <Plug className="w-3.5 h-3.5" /> Connect Chats
                  </button>
                  <button
                    type="button"
                    onClick={handleDisconnect}
                    className="flex items-center gap-1 px-3 py-2 rounded-lg bg-surface-700 hover:bg-surface-600 text-xs font-semibold text-zinc-300 transition"
                  >
                    <Unplug className="w-3.5 h-3.5" /> Stop
                  </button>
                </div>

                <div className="pt-3 border-t border-white/10 space-y-1">
                  <div className="text-[11px] text-zinc-400">
                    Meld / OBS Browser Widget or Steam <code>Shift+Tab</code> URL
                  </div>
                  <div className="flex gap-1.5">
                    <input
                      readOnly
                      value={obsUrl}
                      className="flex-1 bg-surface-900 border border-white/10 rounded-lg px-2.5 py-1.5 text-[11px] font-mono text-indigo-300"
                    />
                    <button
                      type="button"
                      onClick={copyObsUrl}
                      className="flex items-center gap-1 px-2.5 py-1.5 rounded-lg bg-surface-700 hover:bg-surface-600 text-xs font-semibold transition"
                    >
                      {copied ? <Check className="w-3.5 h-3.5 text-emerald-400" /> : <Copy className="w-3.5 h-3.5" />}
                    </button>
                  </div>
                </div>
              </div>
            )}

            {section === "audio" && (
              <div className="space-y-3">
                <div className="text-[11px] text-cyan-300 bg-cyan-500/10 border border-cyan-500/20 rounded-lg px-3 py-2">
                  Plays in your <strong>Default Headphones only</strong> — never heard on stream.
                </div>

                {/* Headphone Chime */}
                <div className="bg-surface-900/70 border border-white/10 rounded-xl p-3 space-y-3">
                  <div className="flex items-center justify-between">
                    <span className="text-xs font-bold text-zinc-100 flex items-center gap-1.5">
                      <Bell className="w-3.5 h-3.5 text-indigo-400" /> Headphone Chat Chime
                    </span>
                    <div className="flex items-center gap-2">
                      <button
                        type="button"
                        onClick={() =>
                          playHeadphoneChime(config.sound_style, config.sound_volume, "twitch")
                        }
                        className="px-2 py-0.5 rounded bg-surface-700 hover:bg-surface-600 text-[11px] text-zinc-200"
                      >
                        Test
                      </button>
                      <input
                        type="checkbox"
                        checked={config.sound_enabled}
                        onChange={(e) => patchConfig({ sound_enabled: e.target.checked })}
                        className="w-4 h-4 accent-indigo-500"
                      />
                    </div>
                  </div>

                  {config.sound_enabled && (
                    <div className="space-y-2.5 pt-1 border-t border-white/5">
                      <div className="grid grid-cols-2 gap-2">
                        <div>
                          <label className="block text-[10px] text-zinc-400 mb-1">Trigger</label>
                          <select
                            value={config.sound_mode || "wakeup"}
                            onChange={(e) => patchConfig({ sound_mode: e.target.value })}
                            className="w-full bg-surface-800 border border-white/10 rounded-lg px-2 py-1.5 text-xs"
                          >
                            <option value="wakeup">Quiet Wakeup (20s+)</option>
                            <option value="mentions">Only @Mentions</option>
                            <option value="all">Every Message</option>
                          </select>
                        </div>
                        <div>
                          <label className="block text-[10px] text-zinc-400 mb-1">Tone</label>
                          <select
                            value={config.sound_style}
                            onChange={(e) => patchConfig({ sound_style: e.target.value })}
                            className="w-full bg-surface-800 border border-white/10 rounded-lg px-2 py-1.5 text-xs"
                          >
                            <option value="soft_pop">Bubble Pop</option>
                            <option value="crystal_tick">Crystal Tick</option>
                            <option value="platform_tone">Platform Pitch</option>
                          </select>
                        </div>
                      </div>

                      <div className="grid grid-cols-2 gap-2.5">
                        <div>
                          <div className="flex justify-between text-[10px] text-zinc-400 mb-1">
                            <span>Volume</span>
                            <span>{Math.round(config.sound_volume * 100)}%</span>
                          </div>
                          <input
                            type="range"
                            min={0.05}
                            max={1.0}
                            step={0.05}
                            value={config.sound_volume}
                            onChange={(e) => patchConfig({ sound_volume: Number(e.target.value) })}
                            className="w-full accent-indigo-500"
                          />
                        </div>
                        <div>
                          <div className="flex justify-between text-[10px] text-zinc-400 mb-1">
                            <span>Cooldown</span>
                            <span>{(config.sound_cooldown_ms / 1000).toFixed(1)}s</span>
                          </div>
                          <input
                            type="range"
                            min={500}
                            max={10000}
                            step={500}
                            value={config.sound_cooldown_ms}
                            onChange={(e) =>
                              patchConfig({ sound_cooldown_ms: Number(e.target.value) })
                            }
                            className="w-full accent-indigo-500"
                          />
                        </div>
                      </div>
                    </div>
                  )}
                </div>

                {/* Whisper TTS */}
                <div className="bg-surface-900/70 border border-white/10 rounded-xl p-3 space-y-3">
                  <div className="flex items-center justify-between">
                    <span className="text-xs font-bold text-zinc-100 flex items-center gap-1.5">
                      <Volume2 className="w-3.5 h-3.5 text-cyan-400" /> Private Whisper TTS
                    </span>
                    <div className="flex items-center gap-1.5">
                      <button
                        type="button"
                        onClick={testVoiceNow}
                        className="px-2 py-0.5 rounded bg-surface-700 hover:bg-surface-600 text-[11px] text-zinc-200"
                      >
                        Test
                      </button>
                      <button
                        type="button"
                        onClick={stopWhisperTts}
                        className="p-1 rounded bg-surface-700 hover:bg-red-500/25 text-zinc-300"
                        title="Stop TTS"
                      >
                        <VolumeX className="w-3 h-3" />
                      </button>
                      <input
                        type="checkbox"
                        checked={config.tts_enabled}
                        onChange={(e) => patchConfig({ tts_enabled: e.target.checked })}
                        className="w-4 h-4 accent-cyan-500 ml-1"
                      />
                    </div>
                  </div>

                  {config.tts_enabled && (
                    <div className="space-y-2.5 pt-1 border-t border-white/5">
                      <select
                        value={config.tts_mode}
                        onChange={(e) => patchConfig({ tts_mode: e.target.value })}
                        className="w-full bg-surface-800 border border-white/10 rounded-lg px-2.5 py-1.5 text-xs"
                      >
                        <option value="all">Read All Short Messages</option>
                        <option value="mentions_subs">Only @Mentions, VIPs & Stream Alerts</option>
                      </select>

                      <div className="grid grid-cols-2 gap-2.5">
                        <div>
                          <div className="flex justify-between text-[10px] text-zinc-400 mb-1">
                            <span>Volume</span>
                            <span>{Math.round(config.tts_volume * 100)}%</span>
                          </div>
                          <input
                            type="range"
                            min={0.1}
                            max={1.0}
                            step={0.05}
                            value={config.tts_volume}
                            onChange={(e) => patchConfig({ tts_volume: Number(e.target.value) })}
                            className="w-full accent-cyan-500"
                          />
                        </div>
                        <div>
                          <div className="flex justify-between text-[10px] text-zinc-400 mb-1">
                            <span>Speed</span>
                            <span>{config.tts_rate.toFixed(2)}x</span>
                          </div>
                          <input
                            type="range"
                            min={0.85}
                            max={1.65}
                            step={0.05}
                            value={config.tts_rate}
                            onChange={(e) => patchConfig({ tts_rate: Number(e.target.value) })}
                            className="w-full accent-cyan-500"
                          />
                        </div>
                      </div>

                      <label className="flex items-center gap-2 text-xs text-zinc-300 cursor-pointer">
                        <input
                          type="checkbox"
                          checked={config.tts_read_author}
                          onChange={(e) => patchConfig({ tts_read_author: e.target.checked })}
                          className="w-3.5 h-3.5 accent-cyan-500 rounded"
                        />
                        <span>Speak sender name</span>
                      </label>
                    </div>
                  )}
                </div>
              </div>
            )}

            {section === "filters" && (
              <div className="space-y-3">
                <div className="flex items-center justify-between text-xs">
                  <span className="text-zinc-400">Protects HUD, OBS Widget & TTS</span>
                  <span className="font-mono text-rose-300 font-semibold">
                    Blocked: {status.blocked_count ?? 0}
                  </span>
                </div>

                <div className="space-y-2">
                  <label className="flex items-center justify-between px-3 py-2 rounded-lg bg-surface-900/70 border border-white/5 cursor-pointer text-xs text-zinc-200">
                    <span>Hide Chatbots (Nightbot, StreamElements...)</span>
                    <input
                      type="checkbox"
                      checked={config.filter_hide_bots ?? true}
                      onChange={(e) => patchConfig({ filter_hide_bots: e.target.checked })}
                      className="w-4 h-4 accent-emerald-500 rounded"
                    />
                  </label>

                  <label className="flex items-center justify-between px-3 py-2 rounded-lg bg-surface-900/70 border border-white/5 cursor-pointer text-xs text-zinc-200">
                    <span>Hide !Commands (!builds, !sens, !discord)</span>
                    <input
                      type="checkbox"
                      checked={!!config.filter_hide_commands}
                      onChange={(e) => patchConfig({ filter_hide_commands: e.target.checked })}
                      className="w-4 h-4 accent-indigo-500 rounded"
                    />
                  </label>

                  <label className="flex items-center justify-between px-3 py-2 rounded-lg bg-surface-900/70 border border-white/5 cursor-pointer text-xs text-zinc-200">
                    <span>Block Spam Links</span>
                    <input
                      type="checkbox"
                      checked={!!config.filter_block_links}
                      onChange={(e) => patchConfig({ filter_block_links: e.target.checked })}
                      className="w-4 h-4 accent-rose-500 rounded"
                    />
                  </label>

                  <label className="flex items-center justify-between px-3 py-2 rounded-lg bg-surface-900/70 border border-white/5 cursor-pointer text-xs text-zinc-200">
                    <span>Block ALL-CAPS Spam</span>
                    <input
                      type="checkbox"
                      checked={!!config.filter_block_caps}
                      onChange={(e) => patchConfig({ filter_block_caps: e.target.checked })}
                      className="w-4 h-4 accent-rose-500 rounded"
                    />
                  </label>
                </div>

                <div>
                  <label className="block text-[11px] text-zinc-400 mb-1">
                    Blocked Words (comma-separated)
                  </label>
                  <input
                    type="text"
                    placeholder="e.g. buy followers, promo"
                    value={config.filter_blocked_words ?? ""}
                    onChange={(e) => patchConfig({ filter_blocked_words: e.target.value })}
                    className="w-full bg-surface-900 border border-white/10 rounded-lg px-2.5 py-1.5 text-xs"
                  />
                </div>

                <div>
                  <label className="block text-[11px] text-zinc-400 mb-1">
                    Muted Users (comma-separated)
                  </label>
                  <input
                    type="text"
                    placeholder="e.g. spambot123, troll99"
                    value={config.filter_blocked_users ?? ""}
                    onChange={(e) => patchConfig({ filter_blocked_users: e.target.value })}
                    className="w-full bg-surface-900 border border-white/10 rounded-lg px-2.5 py-1.5 text-xs"
                  />
                </div>
              </div>
            )}
          </div>
        </div>

        {/* Right Column: Full-Height Live Unified Chat Feed */}
        <div className="lg:col-span-7 bg-surface-800 border border-white/10 rounded-xl p-3.5 flex flex-col min-h-0 relative">
          <div className="flex items-center justify-between mb-2 shrink-0">
            <div className="flex items-center gap-2">
              <h3 className="text-xs font-bold uppercase tracking-wider text-zinc-300">
                Live Chat Feed
              </h3>
              <span className="text-[11px] text-zinc-500">({messages.length})</span>
            </div>
            <div className="flex items-center gap-2">
              {messages.length > 0 && (
                <button
                  type="button"
                  onClick={() => invoke("clear_chat_messages").catch(() => {})}
                  className="flex items-center gap-1 px-2 py-1 rounded bg-surface-700 hover:bg-surface-600 text-[11px] text-zinc-300 transition"
                >
                  <Trash2 className="w-3 h-3" /> Clear
                </button>
              )}
            </div>
          </div>

          <div
            ref={feedContainerRef}
            onScroll={handleFeedScroll}
            className="flex-1 overflow-y-auto space-y-0.5 bg-[#0e0e10] rounded-lg px-3 py-2 border border-white/5"
          >
            {messages.length === 0 ? (
              <div className="h-full flex flex-col items-center justify-center text-center px-6 gap-1.5 text-xs text-zinc-500">
                <p>No chat messages yet.</p>
                <p className="text-[11px] text-zinc-400">
                  Open the <span className="text-indigo-300 font-semibold">Channels</span> tab to
                  connect Twitch / YouTube / Kick, or click <strong>Test</strong> above.
                </p>
              </div>
            ) : (
              messages.map((m) => {
                const eventVisual = getChatEventVisual(m);
                const highlighted =
                  Boolean(eventVisual) || isDirectMentionOrSuperChat(m, config.streamer_name);
                const authorColor = ensureReadableAuthorColor(m.color);
                const platDot =
                  m.platform === "twitch"
                    ? "bg-[#9146ff]"
                    : m.platform === "yt-h"
                    ? "bg-[#ff0033]"
                    : m.platform === "yt-v"
                    ? "bg-[#ff8a00]"
                    : m.platform === "kick"
                    ? "bg-[#53fc18]"
                    : "bg-indigo-500";

                return (
                  <div
                    key={m.id}
                    className={`group flex items-start justify-between gap-2 text-[13px] leading-[1.45] px-2 py-1 rounded transition ${
                      eventVisual
                        ? eventVisual.feedRowClass
                        : highlighted
                        ? "bg-amber-500/15 border-l-2 border-amber-400"
                        : "hover:bg-white/[0.04]"
                    }`}
                  >
                    <div className="min-w-0 flex-1">
                      <span
                        className={`inline-block w-2 h-2 rounded-full mr-1.5 align-middle ${platDot}`}
                        title={m.platform.toUpperCase()}
                      />
                      {m.badges.some((b) => b.toLowerCase() === "broadcaster") && (
                        <span className="inline-block text-[9px] font-black px-1 rounded mr-1 bg-rose-600 text-white align-middle">
                          LIVE
                        </span>
                      )}
                      {m.badges.some((b) => b.toLowerCase() === "moderator") && (
                        <span className="inline-block text-[9px] font-black px-1 rounded mr-1 bg-emerald-600 text-white align-middle">
                          MOD
                        </span>
                      )}
                      {m.badges.some((b) => b.toLowerCase() === "vip") && (
                        <span className="inline-block text-[9px] font-black px-1 rounded mr-1 bg-fuchsia-600 text-white align-middle">
                          VIP
                        </span>
                      )}
                      {eventVisual && (
                        <span
                          className={`inline-block text-[9px] font-extrabold px-1.5 py-0.5 rounded mr-1.5 align-middle ${eventVisual.badgeClass}`}
                        >
                          {eventVisual.label}
                        </span>
                      )}
                      <span className="font-bold mr-1.5" style={{ color: authorColor }}>
                        {m.author}:
                      </span>
                      <span className="text-zinc-100 break-words">
                        {renderTextWithEmotes(m.text, m.emotes, m.platform)}
                      </span>
                    </div>
                    <button
                      type="button"
                      onClick={() => {
                        const cur = (configRef.current.filter_blocked_users ?? "")
                          .split(/[,\n]/)
                          .map((s) => s.trim())
                          .filter(Boolean);
                        const normalizedAuthor = m.author.trim().replace(/^@+/, "").toLowerCase();
                        const alreadyBlocked = cur.some(
                          (u) => u.replace(/^@+/, "").toLowerCase() === normalizedAuthor
                        );
                        if (!alreadyBlocked) {
                          patchConfig({
                            filter_blocked_users: [...cur, m.author.trim()].join(", "),
                          });
                        }
                        setMessages((prev) =>
                          prev.filter(
                            (x) => x.author.trim().toLowerCase() !== m.author.trim().toLowerCase()
                          )
                        );
                      }}
                      className="opacity-0 group-hover:opacity-100 p-0.5 rounded hover:bg-rose-500/20 text-zinc-500 hover:text-rose-300 transition shrink-0"
                      title={`Mute & hide all messages from ${m.author}`}
                    >
                      <Ban className="w-3.5 h-3.5" />
                    </button>
                  </div>
                );
              })
            )}
          </div>

          {pausedByScroll && (
            <button
              type="button"
              onClick={resumeLiveScroll}
              className="absolute bottom-6 left-1/2 -translate-x-1/2 flex items-center gap-2 px-3.5 py-1.5 rounded-lg bg-zinc-900/95 hover:bg-indigo-600 border border-white/15 text-xs font-semibold text-zinc-100 shadow-2xl transition cursor-pointer"
            >
              <Pause className="w-3.5 h-3.5 text-amber-400" />
              <span>
                Chat paused due to scroll
                {unreadCount > 0 ? ` (${unreadCount} new)` : ""}
              </span>
              <ArrowDown className="w-3.5 h-3.5 text-indigo-300" />
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
