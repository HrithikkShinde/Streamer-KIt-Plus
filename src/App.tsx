import { useEffect, useRef, useState } from "react";
import {
  isInteractiveRuntime,
  isTauriRuntime,
  safeInvoke as invoke,
  safeListen as listen,
} from "./utils/tauriBridge";
import {
  Mic,
  SlidersHorizontal,
  MessageSquare,
  Music,
  Settings,
  Minimize2,
  Sparkles,
  MicOff,
  CheckCircle2,
  AlertCircle,
  Radio,
  Activity,
  Shield,
  ShieldCheck,
  X,
} from "lucide-react";
import MicPanel, { clearMicInitCache } from "./components/MicPanel";
import RouterPanel, { clearRouterStateCache } from "./components/RouterPanel";
import ChatPanel from "./components/ChatPanel";
import MusicPanel from "./components/MusicPanel";
import SettingsPanel from "./components/SettingsPanel";
import ChatOverlayWindow from "./components/ChatOverlayWindow";
import VolumeMixerWindow from "./components/VolumeMixerWindow";
import type {
  AudioRecoveryEvent,
  ChatConfig,
  ChatMessage,
  ChatOverlayState,
  FlightCheckStatus,
  StreamerModeStatus,
  UpdateCheckResult,
} from "./types";
import {
  isChatAlertEvent,
  isDirectMentionOrSuperChat,
  playAlertChime,
  playHeadphoneChime,
  playMuteBeep,
  speakPrivateWhisperTts,
} from "./utils/chatAudio";

type Tab = "mic" | "router" | "chat" | "music" | "settings";

const IS_LINUX =
  typeof navigator !== "undefined" && /linux/i.test(navigator.userAgent);

const TABS: { id: Exclude<Tab, "settings">; label: string; sub: string; icon: typeof Mic }[] = [
  { id: "mic", label: "AI Mic Filter", sub: "Sonar Presets & Gate", icon: Mic },
  { id: "router", label: "Audio Router", sub: "Wave Link Dual-Mix", icon: SlidersHorizontal },
  { id: "chat", label: "Stream Chat", sub: "Ghost HUD & Whisper TTS", icon: MessageSquare },
  { id: "music", label: "Now Playing", sub: "Spotify & YT Music", icon: Music },
];

export default function App() {
  const [activeTab, setActiveTab] = useState<Tab>("mic");
  const [flight, setFlight] = useState<FlightCheckStatus | null>(null);
  const [webOverlay, setWebOverlay] = useState<ChatOverlayState | null>(null);
  const [webVolumeMixerOpen, setWebVolumeMixerOpen] = useState(false);
  const [updateAvailableTag, setUpdateAvailableTag] = useState<string | null>(null);
  const [recoveryToast, setRecoveryToast] = useState<AudioRecoveryEvent | null>(null);
  const [streamerToast, setStreamerToast] = useState<StreamerModeStatus | null>(null);
  const [togglingStreamerMode, setTogglingStreamerMode] = useState(false);
  const recoveryTimerRef = useRef<number | null>(null);
  const streamerTimerRef = useRef<number | null>(null);
  const chatCfgRef = useRef<ChatConfig | null>(null);
  const lastChimeRef = useRef<number>(0);
  const lastAnyChatMsgRef = useRef<number>(0);

  const inDesktopRuntime = isTauriRuntime();
  const canRunRuntime = isInteractiveRuntime();

  // Pre-Stream Flight Check & Global Alt+M Panic Mute Audio Confirmation
  useEffect(() => {
    if (!canRunRuntime) return;
    let cancelled = false;
    let flightInFlight = false;
    const refreshFlight = () => {
      if (cancelled || flightInFlight) return;
      if (typeof document !== "undefined" && document.hidden) return;
      flightInFlight = true;
      invoke<FlightCheckStatus>("get_flight_check")
        .then((f) => {
          if (!cancelled) setFlight(f);
        })
        .catch(() => {})
        .finally(() => {
          flightInFlight = false;
        });
    };
    refreshFlight();
    const timer = setInterval(refreshFlight, 1500);
    const unlistenMute = listen<boolean>("mic-mute-changed", (ev) => {
      if (cancelled) return;
      playMuteBeep(ev.payload);
      setFlight((prev) => (prev ? { ...prev, mic_muted: ev.payload } : prev));
    });
    const unlistenOv = !inDesktopRuntime
      ? listen<ChatOverlayState>("chat-overlay-state", (ev) => {
          if (!cancelled) setWebOverlay(ev.payload);
        })
      : Promise.resolve(() => {});
    if (!inDesktopRuntime) {
      invoke<ChatOverlayState>("get_chat_overlay_state")
        .then((ov) => {
          if (!cancelled) setWebOverlay(ov);
        })
        .catch(() => {});
    }
    const unlistenRec = listen<AudioRecoveryEvent>("audio-recovery-event", (ev) => {
      if (cancelled) return;
      setRecoveryToast(ev.payload);
      if (recoveryTimerRef.current !== null) {
        clearTimeout(recoveryTimerRef.current);
        recoveryTimerRef.current = null;
      }
      if (ev.payload.kind === "recovered") {
        recoveryTimerRef.current = window.setTimeout(() => {
          recoveryTimerRef.current = null;
          setRecoveryToast(null);
        }, 7000);
      }
    });
    const unlistenStreamer = listen<StreamerModeStatus>("streamer-mode-changed", (ev) => {
      if (cancelled) return;
      const st = ev.payload;
      setFlight((prev) =>
        prev
          ? {
              ...prev,
              streamer_mode_active: st.active,
              discord_running: st.discord_running,
              broadcast_app_running: st.broadcast_app_running,
            }
          : prev
      );
      setStreamerToast(st);
      if (streamerTimerRef.current !== null) {
        clearTimeout(streamerTimerRef.current);
        streamerTimerRef.current = null;
      }
      streamerTimerRef.current = window.setTimeout(() => {
        streamerTimerRef.current = null;
        setStreamerToast(null);
      }, 5000);
    });
    const unlistenNav = listen<string>("navigate-tab", (ev) => {
      if (cancelled) return;
      const target = ev.payload;
      if (
        target === "mic" ||
        target === "router" ||
        target === "chat" ||
        target === "music" ||
        target === "settings"
      ) {
        setActiveTab(target);
      }
    });
    const unlistenBackup = listen("backup-restored", () => {
      clearMicInitCache();
      clearRouterStateCache();
      if (!cancelled) {
        refreshFlight();
      }
    });
    const unlistenMixerVis = !inDesktopRuntime
      ? listen<boolean>("volume-mixer-visibility", (ev) => {
          if (!cancelled) setWebVolumeMixerOpen(ev.payload);
        })
      : Promise.resolve(() => {});
    invoke<UpdateCheckResult>("check_for_updates")
      .then((res) => {
        if (!cancelled && res.update_available && res.latest) {
          setUpdateAvailableTag(res.latest.tag_name);
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
      clearInterval(timer);
      if (recoveryTimerRef.current !== null) {
        clearTimeout(recoveryTimerRef.current);
        recoveryTimerRef.current = null;
      }
      if (streamerTimerRef.current !== null) {
        clearTimeout(streamerTimerRef.current);
        streamerTimerRef.current = null;
      }
      unlistenMute.then((f) => f()).catch(() => {});
      unlistenOv.then((f) => f()).catch(() => {});
      unlistenRec.then((f) => f()).catch(() => {});
      unlistenStreamer.then((f) => f()).catch(() => {});
      unlistenNav.then((f) => f()).catch(() => {});
      unlistenBackup.then((f) => f()).catch(() => {});
      unlistenMixerVis.then((f) => f()).catch(() => {});
    };
  }, [canRunRuntime, inDesktopRuntime]);

  // Linux in-window fallback: Alt+S / Alt+M while the main window is focused
  // (the XDG GlobalShortcuts portal handles the global case when unfocused).
  useEffect(() => {
    if (!IS_LINUX) return;
    const onKeyDown = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      if (
        target &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.tagName === "SELECT" ||
          target.isContentEditable)
      ) {
        return;
      }
      if (!e.altKey || e.ctrlKey || e.metaKey || e.shiftKey || e.repeat) return;
      const key = e.key.toLowerCase();
      if (key === "m") {
        e.preventDefault();
        invoke("toggle_mic_mute").catch(() => {});
      } else if (key === "s") {
        e.preventDefault();
        invoke("toggle_streamer_mode").catch(() => {});
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  const handleToggleStreamerMode = async () => {
    if (togglingStreamerMode) return;
    setTogglingStreamerMode(true);
    try {
      const st = await invoke<StreamerModeStatus>("toggle_streamer_mode");
      setFlight((prev) =>
        prev
          ? {
              ...prev,
              streamer_mode_active: st.active,
              discord_running: st.discord_running,
              broadcast_app_running: st.broadcast_app_running,
            }
          : prev
      );
    } catch {
      // Event listener / next poll will keep state accurate
    } finally {
      setTogglingStreamerMode(false);
    }
  };

  // Persistent Private Headphone Audio Cues & Whisper TTS listener (works across all tabs & when minimized to Tray!)
  useEffect(() => {
    if (!canRunRuntime) return;
    let cancelled = false;
    invoke<ChatConfig>("get_chat_config")
      .then((c) => {
        if (!cancelled && chatCfgRef.current === null) {
          chatCfgRef.current = c;
        }
      })
      .catch(() => {});

    const unlistenCfg = listen<ChatConfig>("chat-config-updated", (ev) => {
      if (!cancelled) chatCfgRef.current = ev.payload;
    });

    const unlistenMsg = listen<ChatMessage>("chat-message", (ev) => {
      if (cancelled) return;
      const cfg = chatCfgRef.current;
      if (!cfg) return;

      const now = Date.now();
      const quietGapMs = now - lastAnyChatMsgRef.current;
      lastAnyChatMsgRef.current = now;

      if (cfg.sound_enabled) {
        const isAlert = isChatAlertEvent(ev.payload);
        const mode = cfg.sound_mode || "wakeup";
        const isMention = isDirectMentionOrSuperChat(ev.payload, cfg.streamer_name);
        const cooldownMs = isAlert
          ? Math.min(600, cfg.sound_cooldown_ms ?? 2500)
          : cfg.sound_cooldown_ms ?? 2500;
        const cooldownElapsed = now - lastChimeRef.current >= cooldownMs;
        const shouldChime =
          cooldownElapsed &&
          (isAlert ||
            (mode === "all"
              ? true
              : mode === "mentions"
              ? isMention
              : quietGapMs >= 20000 || isMention));

        if (shouldChime) {
          lastChimeRef.current = now;
          if (isAlert) {
            playAlertChime(cfg.sound_volume ?? 0.45);
          } else {
            playHeadphoneChime(
              cfg.sound_style || "soft_pop",
              cfg.sound_volume ?? 0.45,
              ev.payload.platform
            );
          }
        }
      }

      if (cfg.tts_enabled) {
        speakPrivateWhisperTts(ev.payload, cfg);
      }
    });

    return () => {
      cancelled = true;
      unlistenCfg.then((f) => f()).catch(() => {});
      unlistenMsg.then((f) => f()).catch(() => {});
    };
  }, [canRunRuntime]);

  return (
    <div className="h-screen w-screen flex bg-surface-900 text-zinc-100 overflow-hidden">
      {/* Sidebar */}
      <aside className="w-64 flex-shrink-0 bg-surface-800 border-r border-white/10 flex flex-col p-4">
        <div className="flex items-center gap-2.5 px-2 pb-5 border-b border-white/10">
          <div className="w-9 h-9 rounded-xl bg-gradient-to-br from-indigo-500 to-cyan-400 flex items-center justify-center shadow-lg shadow-indigo-500/20">
            <Sparkles className="w-5 h-5 text-white" />
          </div>
          <div>
            <div className="font-extrabold text-sm tracking-tight">STREAMER KIT</div>
            <div className="text-[11px] text-zinc-400">All-in-One Studio</div>
          </div>
        </div>

        <nav className="mt-4 space-y-1.5 flex-1">
          {TABS.map((t) => {
            const Icon = t.icon;
            const active = activeTab === t.id;
            return (
              <button
                key={t.id}
                onClick={() => setActiveTab(t.id)}
                className={`w-full flex items-center gap-3 px-3 py-2.5 rounded-xl text-left transition ${
                  active
                    ? "bg-indigo-600/20 border border-indigo-500/40 text-white"
                    : "border border-transparent text-zinc-400 hover:bg-surface-700/60 hover:text-zinc-200"
                }`}
              >
                <Icon className={`w-4 h-4 ${active ? "text-indigo-400" : ""}`} />
                <div className="flex-1 min-w-0">
                  <div className="text-xs font-bold">{t.label}</div>
                  <div className="text-[10px] text-zinc-500">{t.sub}</div>
                </div>
              </button>
            );
          })}
        </nav>

        <div className="mt-auto pt-3 border-t border-white/10 space-y-2">
          <button
            onClick={() =>
              invoke("hide_main_to_tray").catch((e) =>
                console.error("[StreamerKit] hide_main_to_tray failed:", e)
              )
            }
            disabled={!inDesktopRuntime}
            className="w-full flex items-center justify-center gap-2 px-3 py-2 rounded-lg bg-surface-700/80 hover:bg-surface-700 border border-white/10 text-xs font-semibold text-zinc-200 transition disabled:opacity-50 disabled:cursor-not-allowed"
            title="Hide window from Taskbar into the System Tray"
          >
            <Minimize2 className="w-3.5 h-3.5 text-indigo-400" />
            Hide to System Tray
          </button>

          <button
            type="button"
            onClick={() => setActiveTab("settings")}
            className={`w-full flex items-center gap-2.5 px-3 py-2 rounded-xl text-left transition ${
              activeTab === "settings"
                ? "bg-indigo-600/20 border border-indigo-500/40 text-white"
                : updateAvailableTag
                ? "bg-emerald-500/10 border border-emerald-400/35 text-emerald-100 hover:bg-emerald-500/15"
                : "border border-transparent text-zinc-400 hover:bg-surface-700/60 hover:text-zinc-200"
            }`}
            title={
              updateAvailableTag
                ? `App Settings — Update available (${updateAvailableTag})`
                : "App Settings (Tray, 80% Mic, Latency & Updates)"
            }
          >
            <Settings
              className={`w-4 h-4 flex-shrink-0 ${
                activeTab === "settings"
                  ? "text-indigo-400"
                  : updateAvailableTag
                  ? "text-emerald-400"
                  : ""
              }`}
            />
            <span className="flex-1 text-xs font-bold truncate">App Settings</span>
            {updateAvailableTag && (
              <span
                className="px-1.5 py-0.5 rounded bg-emerald-500/20 border border-emerald-400/40 text-[9px] font-bold text-emerald-300 shrink-0"
                title={`Update available: ${updateAvailableTag}`}
              >
                Update
              </span>
            )}
          </button>

          <div className="px-2 pt-0.5 text-[11px] text-zinc-500">
            OBS Server: <span className="font-mono text-zinc-300">127.0.0.1:17890</span>
          </div>
        </div>
      </aside>

      {/* Main Content */}
      <main className="flex-1 overflow-y-auto p-6 space-y-4">
        {!inDesktopRuntime && (
          <div className="flex flex-wrap items-center justify-between gap-2 px-4 py-2 rounded-xl bg-emerald-500/10 border border-emerald-500/30 text-emerald-200 text-xs">
            <div className="flex items-center gap-2">
              <Radio className="w-4 h-4 flex-shrink-0 text-emerald-400 animate-pulse" />
              <span>
                <strong>Live Web Sandbox Active:</strong> Test AI Mic DSP (real browser mic or test signal),
                Audio Router dual-mix &amp; auto-ducking, live Twitch/Kick chat, Ghost HUD, Now Playing, and{" "}
                <span className="font-mono">Alt+M</span> mute right here.
              </span>
            </div>
            <div className="flex items-center gap-2">
              <button
                type="button"
                onClick={() => setWebVolumeMixerOpen((open) => !open)}
                className="px-2.5 py-1 rounded-lg bg-indigo-600/30 hover:bg-indigo-600/45 border border-indigo-400/40 text-[11px] font-bold text-indigo-100 transition whitespace-nowrap shrink-0"
              >
                {webVolumeMixerOpen ? "Hide Tray Volume Mixer" : "Try Tray Volume Mixer"}
              </button>
              <button
                type="button"
                onClick={() =>
                  invoke("set_chat_overlay_visible", { visible: !(webOverlay?.visible ?? false) }).catch(
                    () => {}
                  )
                }
                className="px-2.5 py-1 rounded-lg bg-emerald-600/30 hover:bg-emerald-600/45 border border-emerald-400/40 text-[11px] font-bold text-emerald-100 transition whitespace-nowrap shrink-0"
              >
                {webOverlay?.visible ? "Hide Live Ghost HUD" : "Show Live Ghost HUD"}
              </button>
            </div>
          </div>
        )}
        {flight && (
          <div className="flex flex-wrap items-center justify-between gap-2 px-4 py-2 rounded-xl bg-surface-800/90 border border-white/10 text-[11px]">
            <div className="flex flex-wrap items-center gap-3">
              <span className="font-bold uppercase tracking-wider text-zinc-400">
                Flight Check
              </span>
              <span
                className={`inline-flex items-center gap-1 font-semibold ${
                  flight.mic_recovering
                    ? "text-cyan-300 animate-pulse"
                    : flight.mic_running
                    ? "text-emerald-300"
                    : "text-amber-300"
                }`}
              >
                {flight.mic_running ? (
                  <CheckCircle2 className="w-3.5 h-3.5" />
                ) : (
                  <AlertCircle className="w-3.5 h-3.5" />
                )}
                AI Mic{" "}
                {flight.mic_recovering
                  ? "Recovering..."
                  : flight.mic_running
                  ? "Active"
                  : "Stopped"}
              </span>
              {flight.mic_running && !flight.mic_recovering && (
                <span
                  className={`inline-flex items-center gap-1 font-mono font-bold ${
                    flight.latency_health === "critical"
                      ? "text-rose-300"
                      : flight.latency_health === "warn"
                      ? "text-amber-300"
                      : "text-emerald-300"
                  }`}
                  title="Live end-to-end AI Mic DSP pipeline latency"
                >
                  <Activity className="w-3.5 h-3.5" />
                  {Math.round(flight.latency_total_ms ?? 0)} ms
                </span>
              )}
              <span
                className={`inline-flex items-center gap-1 font-semibold ${
                  flight.hw_mic_locked ? "text-emerald-300" : "text-zinc-400"
                }`}
              >
                <CheckCircle2 className="w-3.5 h-3.5" />
                USB Mic {flight.hw_mic_locked ? `${flight.hw_mic_pct}% Lock` : "Unlocked"}
              </span>
              <span
                className={`inline-flex items-center gap-1 font-semibold ${
                  flight.stream_cable_active ? "text-emerald-300" : "text-zinc-400"
                }`}
              >
                {flight.stream_cable_active ? (
                  <CheckCircle2 className="w-3.5 h-3.5" />
                ) : (
                  <AlertCircle className="w-3.5 h-3.5" />
                )}
                Stream Cable {flight.stream_cable_active ? "Live" : "Idle"}
              </span>
              <span
                className={`inline-flex items-center gap-1 font-semibold ${
                  typeof navigator !== "undefined" && /linux/i.test(navigator.userAgent)
                    ? "text-cyan-300"
                    : flight.ghost_hud_capture_hidden
                    ? "text-emerald-300"
                    : "text-amber-300"
                }`}
              >
                <CheckCircle2 className="w-3.5 h-3.5" />
                {typeof navigator !== "undefined" && /linux/i.test(navigator.userAgent)
                  ? "Ghost HUD (Use OBS Window Capture)"
                  : `Ghost HUD ${flight.ghost_hud_capture_hidden ? "Capture-Hidden" : "Visible to OBS"}`}
              </span>
              <span className="text-zinc-300 font-semibold">
                Chats: {flight.connected_chats}/4
              </span>
            </div>

            <div className="flex items-center gap-2">
              <button
                type="button"
                disabled={togglingStreamerMode}
                onClick={handleToggleStreamerMode}
                className={`inline-flex items-center gap-1.5 px-3 py-1 rounded-lg font-bold transition disabled:opacity-60 ${
                  flight.streamer_mode_active
                    ? "bg-indigo-600 hover:bg-indigo-500 text-white shadow-md shadow-indigo-500/25 border border-indigo-400/50"
                    : "bg-surface-700 hover:bg-surface-600 text-zinc-200 border border-white/10"
                }`}
                title={
                  flight.streamer_mode_active
                    ? "Streamer Mode Active — click or press Alt+S to exit & turn off Discord Streamer Mode"
                    : flight.discord_running
                    ? "Enable Streamer Mode & auto-enable Discord Streamer Mode (Alt+S)"
                    : "Enable Streamer Mode — hides Ghost HUD from capture & syncs Discord when open (Alt+S)"
                }
              >
                {flight.streamer_mode_active ? (
                  <>
                    <ShieldCheck className="w-3.5 h-3.5 text-cyan-200" /> Streamer Mode ON
                    {" (Alt+S)"}
                  </>
                ) : (
                  <>
                    <Shield className="w-3.5 h-3.5 text-indigo-400" /> Streamer Mode
                    {" (Alt+S)"}
                  </>
                )}
              </button>

              <button
                type="button"
                onClick={() =>
                  invoke("toggle_mic_mute").catch((e) =>
                    console.error("[StreamerKit] toggle_mic_mute failed:", e)
                  )
                }
                className={`inline-flex items-center gap-1.5 px-3 py-1 rounded-lg font-bold transition ${
                  flight.mic_muted
                    ? "bg-red-600 hover:bg-red-500 text-white animate-pulse"
                    : "bg-surface-700 hover:bg-surface-600 text-zinc-200 border border-white/10"
                }`}
                title="Instant Global Panic / Cough Mute (Alt+M)"
              >
                {flight.mic_muted ? (
                  <>
                    <MicOff className="w-3.5 h-3.5" /> MIC MUTED{" (Alt+M)"}
                  </>
                ) : (
                  <>
                    <Mic className="w-3.5 h-3.5 text-emerald-400" /> Mic Live
                    {" (Alt+M)"}
                  </>
                )}
              </button>
            </div>
          </div>
        )}
        {streamerToast && (
          <div
            className={`flex items-center justify-between gap-2 px-4 py-2 rounded-xl border text-xs ${
              streamerToast.active
                ? "bg-indigo-500/15 border-indigo-400/35 text-indigo-100"
                : "bg-surface-800/90 border-white/15 text-zinc-200"
            }`}
          >
            <div className="flex items-center gap-2">
              {streamerToast.active ? (
                <ShieldCheck className="w-4 h-4 text-indigo-300 flex-shrink-0" />
              ) : (
                <Shield className="w-4 h-4 text-zinc-400 flex-shrink-0" />
              )}
              <span>{streamerToast.message}</span>
            </div>
            <div className="flex items-center gap-2">
              {activeTab !== "settings" && (
                <button
                  type="button"
                  onClick={() => {
                    setActiveTab("settings");
                    setStreamerToast(null);
                  }}
                  className="px-2 py-0.5 rounded bg-white/10 hover:bg-white/15 text-[11px] font-semibold text-indigo-200"
                >
                  Discord Sync Setup
                </button>
              )}
              <button
                type="button"
                onClick={() => setStreamerToast(null)}
                className="opacity-70 hover:opacity-100"
                aria-label="Dismiss streamer mode toast"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>
          </div>
        )}
        {recoveryToast && activeTab !== "mic" && (
          <div
            className={`flex items-center justify-between gap-2 px-4 py-2 rounded-xl border text-xs ${
              recoveryToast.kind === "recovered"
                ? "bg-emerald-500/10 border-emerald-500/30 text-emerald-200"
                : recoveryToast.kind === "recovering"
                ? "bg-cyan-500/10 border-cyan-400/35 text-cyan-200"
                : "bg-rose-500/15 border-rose-500/30 text-rose-200"
            }`}
          >
            <span>{recoveryToast.message}</span>
            <button
              type="button"
              onClick={() => setRecoveryToast(null)}
              className="opacity-70 hover:opacity-100"
              aria-label="Dismiss recovery toast"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          </div>
        )}
        {activeTab === "mic" && <MicPanel />}
        {activeTab === "router" && <RouterPanel />}
        {activeTab === "chat" && <ChatPanel />}
        {activeTab === "music" && <MusicPanel />}
        {activeTab === "settings" && (
          <SettingsPanel onUpdateAvailable={setUpdateAvailableTag} />
        )}
      </main>

      {/* Embedded Live Ghost HUD Preview in Web Sandbox Mode */}
      {!inDesktopRuntime && webOverlay?.visible && (
        <div
          className={`fixed bottom-5 right-5 w-[350px] h-[310px] z-40 rounded-2xl overflow-hidden ${
            webOverlay.clickthrough ? "pointer-events-none" : "pointer-events-auto shadow-2xl"
          }`}
        >
          <ChatOverlayWindow embedded />
        </div>
      )}

      {/* Embedded Tray Volume Mixer Preview in Web Sandbox Mode */}
      {!inDesktopRuntime && webVolumeMixerOpen && (
        <div className="fixed bottom-5 right-5 z-50">
          <VolumeMixerWindow
            embedded
            onClose={() => setWebVolumeMixerOpen(false)}
            onOpenFullMixer={() => {
              setWebVolumeMixerOpen(false);
              setActiveTab("router");
            }}
          />
        </div>
      )}
    </div>
  );
}
