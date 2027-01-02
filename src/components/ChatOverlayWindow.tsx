import { useEffect, useMemo, useRef, useState } from "react";
import {
  isInteractiveRuntime,
  safeInvoke as invoke,
  safeListen as listen,
  startWindowDragging,
} from "../utils/tauriBridge";
import { Eye, Lock, ShieldCheck, Move } from "lucide-react";
import type { ChatConfig, ChatMessage, ChatOverlayState } from "../types";
import { ensureReadableAuthorColor, isDirectMentionOrSuperChat } from "../utils/chatAudio";
import { getChatEventVisual } from "../utils/chatEvents";
import { preloadGlobalEmotes, renderTextWithEmotes, useEmotesVersion } from "../utils/emotes";

interface TimedChatMessage extends ChatMessage {
  receivedAt: number;
}

const IS_LINUX =
  typeof navigator !== "undefined" && /linux/i.test(navigator.userAgent);

function PlatformMiniDot({ platform }: { platform: string }) {
  const color =
    platform === "twitch"
      ? "#9146ff"
      : platform === "yt-h"
      ? "#ff0033"
      : platform === "yt-v"
      ? "#ff8a00"
      : platform === "kick"
      ? "#53fc18"
      : "#6366f1";

  return (
    <span
      className="inline-block w-2 h-2 rounded-full mr-1.5 align-middle shrink-0"
      style={{
        backgroundColor: color,
        boxShadow: "0 0 4px rgba(0,0,0,0.9)",
      }}
    />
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

export default function ChatOverlayWindow({ embedded = false }: { embedded?: boolean } = {}) {
  const [messages, setMessages] = useState<TimedChatMessage[]>([]);
  const [config, setConfig] = useState<ChatConfig>(DEFAULT_CFG);
  const [overlayState, setOverlayState] = useState<ChatOverlayState>({
    visible: false,
    clickthrough: true,
    hide_from_capture: true,
    cursor_hovering: false,
    peeking: false,
  });
  const [nowTick, setNowTick] = useState(() => Date.now());
  const scrollRef = useRef<HTMLDivElement>(null);
  const emotesVersion = useEmotesVersion();

  const inDesktopRuntime = isInteractiveRuntime();
  const linuxTransparentHud = IS_LINUX && !embedded;

  useEffect(() => {
    let cancelled = false;
    preloadGlobalEmotes();
    if (!inDesktopRuntime) return;
    invoke<ChatConfig>("get_chat_config")
      .then((c) => {
        if (!cancelled) setConfig(c);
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
        const now = Date.now();
        setMessages((prev) => {
          const seen = new Set(prev.map((m) => m.id));
          const merged: TimedChatMessage[] = [
            ...prev,
            ...recent
              .slice(-45)
              .filter((m) => {
                if (seen.has(m.id)) return false;
                seen.add(m.id);
                return true;
              })
              .map((m) => ({ ...m, receivedAt: now })),
          ];
          return merged.slice(-45);
        });
      })
      .catch(() => {});

    const unlistenMsg = listen<ChatMessage>("chat-message", (ev) => {
      if (cancelled) return;
      const incoming: TimedChatMessage = { ...ev.payload, receivedAt: Date.now() };
      setMessages((prev) => {
        if (prev.some((x) => x.id === incoming.id)) return prev;
        return [...prev.slice(-49), incoming];
      });
    });

    const unlistenClear = listen("chat-cleared", () => {
      if (!cancelled) setMessages([]);
    });

    const unlistenCfg = listen<ChatConfig>("chat-config-updated", (ev) => {
      if (!cancelled) setConfig(ev.payload);
    });

    const unlistenOv = listen<ChatOverlayState>("chat-overlay-state", (ev) => {
      if (!cancelled) setOverlayState(ev.payload);
    });

    const unlistenLegacyLock = listen<boolean>("overlay-lock-changed", (ev) => {
      if (!cancelled) setOverlayState((prev) => ({ ...prev, clickthrough: ev.payload }));
    });

    return () => {
      cancelled = true;
      unlistenMsg.then((f) => f()).catch(() => {});
      unlistenClear.then((f) => f()).catch(() => {});
      unlistenCfg.then((f) => f()).catch(() => {});
      unlistenOv.then((f) => f()).catch(() => {});
      unlistenLegacyLock.then((f) => f()).catch(() => {});
    };
  }, [inDesktopRuntime]);

  const locked = overlayState.clickthrough;
  const isPeeking = overlayState.peeking;
  const isDodging = locked && config.mouse_dodge_enabled && overlayState.cursor_hovering;
  const fadeMs = (config.auto_fade_secs ?? 0) * 1000;
  const hasUnexpiredMessages =
    fadeMs > 0 &&
    messages.some((m) => nowTick - (m.receivedAt ?? nowTick) < fadeMs + 1000);
  const autoFadeActive =
    inDesktopRuntime &&
    (embedded || overlayState.visible) &&
    locked &&
    !isPeeking &&
    fadeMs > 0 &&
    hasUnexpiredMessages;

  useEffect(() => {
    setNowTick(Date.now());
  }, [locked, isPeeking]);

  useEffect(() => {
    if (!autoFadeActive) return;
    setNowTick(Date.now());
    const fadeTimer = setInterval(() => {
      setNowTick(Date.now());
    }, 500);
    return () => clearInterval(fadeTimer);
  }, [autoFadeActive]);

  useEffect(() => {
    const el = scrollRef.current;
    if (el) {
      el.scrollTop = el.scrollHeight;
    }
  }, [messages, overlayState.peeking]);

  const visibleMessages = useMemo(() => {
    const maxCount = isPeeking || !locked ? 24 : Math.max(3, config.max_messages || 6);
    const sliced = messages.slice(-maxCount);
    if (!locked || isPeeking || !config.auto_fade_secs || config.auto_fade_secs <= 0) {
      return sliced;
    }
    const maxAgeMs = config.auto_fade_secs * 1000;
    return sliced.filter((m) => nowTick - m.receivedAt < maxAgeMs);
  }, [messages, locked, isPeeking, config.max_messages, config.auto_fade_secs, nowTick]);

  const containerOpacity = isDodging ? 0.06 : Math.max(0.2, Math.min(1.0, config.opacity || 0.85));
  const isMinimal = config.hud_theme !== "glass";
  const visibleMessageSignature = useMemo(
    () =>
      visibleMessages
        .map((m) => {
          const ageMs = nowTick - m.receivedAt;
          const isDying =
            locked && !isPeeking && fadeMs > 0 && ageMs > Math.max(0, fadeMs - 1400);
          return `${m.id}:${isDying ? 1 : 0}`;
        })
        .join("|"),
    [visibleMessages, nowTick, locked, isPeeking, fadeMs]
  );

  // On Linux WebKitGTK transparent windows, schedule a full GTK3/WebKit backing-store
  // invalidation after React commits and paints layout changes so stale frames cannot overlap.
  useEffect(() => {
    if (!linuxTransparentHud || !inDesktopRuntime || !overlayState.visible) return;
    let raf2Id: number | null = null;
    const raf1Id = window.requestAnimationFrame(() => {
      raf2Id = window.requestAnimationFrame(() => {
        invoke("repaint_chat_overlay").catch(() => {});
      });
    });
    return () => {
      window.cancelAnimationFrame(raf1Id);
      if (raf2Id !== null) {
        window.cancelAnimationFrame(raf2Id);
      }
    };
  }, [
    linuxTransparentHud,
    inDesktopRuntime,
    overlayState.visible,
    visibleMessageSignature,
    locked,
    isPeeking,
    isDodging,
    config.hud_theme,
    config.opacity,
    config.font_size,
    emotesVersion,
  ]);

  const lockNow = () => {
    invoke("set_chat_overlay_clickthrough", { clickthrough: true }).catch(() => {});
  };

  // On standalone Linux transparent HUD, keep the full-screen root at opacity 1 unless
  // actively hover-dodging so WebKitGTK does not allocate an offscreen opacity group
  // over transparent pixels (which retains dirty regions when chat rows shift up).
  const rootOpacity = !locked
    ? 1
    : linuxTransparentHud && !isDodging
    ? 1
    : containerOpacity;

  return (
    <div
      className={`${embedded ? "h-full w-full rounded-2xl" : "h-screen w-screen"} flex flex-col bg-transparent select-none overflow-hidden no-scrollbar ${
        linuxTransparentHud ? "" : "transition-opacity duration-150"
      } ${
        !locked
          ? "p-2 border-2 border-dashed border-indigo-400/70 bg-zinc-950/75"
          : embedded
          ? "p-2 border border-white/10 bg-zinc-950/55 backdrop-blur-md"
          : "p-1.5 border-0 shadow-none outline-none"
      }`}
      style={{ opacity: rootOpacity }}
    >
      {/* Unlocked Move / Resize Header ONLY */}
      {!locked && (
        <div
          onMouseDown={(e) => {
            if (e.button !== 0 || (e.target as HTMLElement).closest("button")) return;
            startWindowDragging().catch(() => {});
          }}
          className="mb-2 flex items-center justify-between gap-2 px-3 py-2 rounded-lg bg-zinc-950/95 border border-indigo-500/45 cursor-move text-xs text-zinc-200"
        >
          <div className="flex items-center gap-2 min-w-0">
            <Move className="w-3.5 h-3.5 text-indigo-400 shrink-0" />
            <span className="font-bold truncate">Move / Resize Zone</span>
            {overlayState.hide_from_capture && (
              <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-emerald-500/20 text-[10px] font-semibold text-emerald-300 shrink-0">
                <ShieldCheck className="w-3 h-3" /> Stream-Invisible
              </span>
            )}
          </div>
          <button
            type="button"
            onClick={lockNow}
            className="flex items-center gap-1 px-2.5 py-1 rounded-md bg-amber-500 hover:bg-amber-400 text-zinc-950 font-bold text-[11px] shrink-0 transition cursor-pointer"
            title="Lock Click-Through & Hide Box (Alt+L)"
          >
            <Lock className="w-3 h-3" /> Done / Lock (Alt+L)
          </button>
        </div>
      )}

      {/* Subtle Peek Pill */}
      {locked && isPeeking && (
        <div className="mb-1 self-start inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-zinc-950/80 text-[10px] font-bold text-indigo-300">
          <Eye className="w-3 h-3" /> Peek (10s • Alt+C)
        </div>
      )}

      {/* Unlocked Empty Placement Hint */}
      {!locked && visibleMessages.length === 0 && (
        <div className="my-auto mx-auto text-center px-3 py-2.5 rounded-lg bg-zinc-950/85 text-xs text-zinc-300 max-w-xs">
          Drag this zone where you want chat to appear, then click{" "}
          <span className="text-amber-400 font-bold">Done / Lock (Alt+L)</span> — the border box
          disappears 100%!
        </div>
      )}

      {/* Zero-Scrollbar Compact Message Flow */}
      <div
        ref={scrollRef}
        className={`flex-1 flex flex-col justify-end gap-1 no-scrollbar ${
          !locked ? "overflow-y-auto" : "overflow-hidden"
        }`}
      >
        {visibleMessages.map((m) => {
          const eventVisual = getChatEventVisual(m);
          const highlighted =
            Boolean(eventVisual) || isDirectMentionOrSuperChat(m, config.streamer_name);
          const authorColor = ensureReadableAuthorColor(m.color);
          const ageMs = nowTick - m.receivedAt;
          const fadeMs = (config.auto_fade_secs || 0) * 1000;
          const isDying =
            locked && !isPeeking && fadeMs > 0 && ageMs > Math.max(0, fadeMs - 1400);
          const clampClass = locked && !isPeeking ? "line-clamp-2" : "";

          if (isMinimal) {
            return (
              <div
                key={m.id}
                style={{
                  fontSize: `${config.font_size || 13}px`,
                  textShadow:
                    "0 1px 2px rgba(0,0,0,0.98), -1px -1px 0 rgba(0,0,0,0.94), 1px -1px 0 rgba(0,0,0,0.94), -1px 1px 0 rgba(0,0,0,0.94), 1px 1px 0 rgba(0,0,0,0.94)",
                }}
                className={`shrink-0 px-1 py-0.5 leading-snug ${
                  linuxTransparentHud ? "" : "transition-opacity duration-500"
                } ${clampClass} ${
                  isDying ? "opacity-15" : "opacity-100"
                } ${
                  eventVisual
                    ? eventVisual.hudMinimalClass
                    : highlighted
                    ? "rounded bg-amber-500/25 pl-2 border-l-2 border-amber-400"
                    : ""
                }`}
              >
                <PlatformMiniDot platform={m.platform} />
                {eventVisual && (
                  <span
                    className={`inline-block text-[9px] font-extrabold px-1.5 py-0.5 rounded mr-1 align-middle ${eventVisual.badgeClass}`}
                    style={{ textShadow: "none" }}
                  >
                    {eventVisual.label}
                  </span>
                )}
                <span className="font-bold mr-1" style={{ color: authorColor }}>
                  {m.author}:
                </span>
                <span className="text-zinc-50 font-medium break-words">
                  {renderTextWithEmotes(m.text, m.emotes, m.platform)}
                </span>
              </div>
            );
          }

          const glassRgb = eventVisual
            ? eventVisual.hudGlassBgRgb
            : highlighted
            ? "120, 83, 14"
            : "10, 11, 16";
          const glassAlpha =
            eventVisual || highlighted
              ? Math.min(0.88, (config.opacity || 0.85) * 0.72)
              : Math.min(0.84, (config.opacity || 0.85) * 0.78);

          return (
            <div
              key={m.id}
              style={{
                fontSize: `${config.font_size || 13}px`,
                backgroundColor: `rgba(${glassRgb}, ${glassAlpha})`,
              }}
              className={`shrink-0 rounded-md px-2 py-1 leading-snug ${
                linuxTransparentHud ? "" : "transition-opacity duration-500"
              } ${clampClass} ${
                eventVisual
                  ? eventVisual.hudGlassBorderClass
                  : highlighted
                  ? "border-l-2 border-l-amber-400"
                  : ""
              } ${isDying ? "opacity-15" : "opacity-100"}`}
            >
              <PlatformMiniDot platform={m.platform} />
              {eventVisual && (
                <span
                  className={`inline-block text-[9px] font-extrabold px-1.5 py-0.5 rounded mr-1 align-middle ${eventVisual.badgeClass}`}
                >
                  {eventVisual.label}
                </span>
              )}
              <span className="font-bold mr-1" style={{ color: authorColor }}>
                {m.author}:
              </span>
              <span className="text-zinc-100 break-words">
                {renderTextWithEmotes(m.text, m.emotes, m.platform)}
              </span>
            </div>
          );
        })}
      </div>
    </div>
  );
}
