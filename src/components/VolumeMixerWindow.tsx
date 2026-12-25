import { useCallback, useEffect, useRef, useState } from "react";
import {
  isInteractiveRuntime,
  safeInvoke as invoke,
  safeListen as listen,
} from "../utils/tauriBridge";
import {
  Gamepad2,
  Globe,
  Headphones,
  Lock,
  MessageCircle,
  Music2,
  SlidersHorizontal,
  Volume2,
  VolumeX,
  X,
} from "lucide-react";
import type {
  AvailableAppInfo,
  RouterMeterSnapshot,
  RouterState,
  StripConfig,
} from "../types";

const STRIP_META: Record<
  string,
  {
    title: string;
    icon: typeof Gamepad2;
    accent: string;
  }
> = {
  game: {
    title: "Game",
    icon: Gamepad2,
    accent: "#38bdf8",
  },
  voice: {
    title: "Voice Chat",
    icon: MessageCircle,
    accent: "#818cf8",
  },
  music: {
    title: "Music",
    icon: Music2,
    accent: "#34d399",
  },
  browser: {
    title: "Browser",
    icon: Globe,
    accent: "#fb923c",
  },
};

function dbToMeterPercent(db: number): number {
  const clamped = Math.max(-58, Math.min(0, db));
  return ((clamped + 58) / 58) * 100;
}

function summarizeStripApps(
  stripId: string,
  availableApps: AvailableAppInfo[]
): string {
  const names: string[] = [];
  const seen = new Set<string>();
  for (const app of availableApps) {
    if (app.assigned_strip !== stripId) continue;
    if (seen.has(app.app_key)) continue;
    seen.add(app.app_key);
    names.push(app.display_name);
  }
  if (names.length === 0) return "No apps";
  if (names.length <= 2) return names.join(" · ");
  return `${names[0]} +${names.length - 1}`;
}

interface MiniVerticalFaderProps {
  ariaLabel: string;
  value: number;
  muted: boolean;
  meterPct?: number;
  accentColor: string;
  lockedByIem?: boolean;
  onChange: (next: number) => void;
  onToggleMute: () => void;
}

function MiniVerticalFader({
  ariaLabel,
  value,
  muted,
  meterPct = 0,
  accentColor,
  lockedByIem = false,
  onChange,
  onToggleMute,
}: MiniVerticalFaderProps) {
  const railRef = useRef<HTMLDivElement>(null);
  const [dragging, setDragging] = useState(false);
  const valueRef = useRef(value);
  const onChangeRef = useRef(onChange);

  useEffect(() => {
    valueRef.current = value;
    onChangeRef.current = onChange;
  }, [value, onChange]);

  useEffect(() => {
    const el = railRef.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      const step = e.deltaY < 0 ? 0.02 : -0.02;
      const next = Math.max(0, Math.min(1, valueRef.current + step));
      onChangeRef.current(Math.round(next * 100) / 100);
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => {
      el.removeEventListener("wheel", onWheel);
    };
  }, []);

  const updateFromClientY = (clientY: number) => {
    const el = railRef.current;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    const pad = 8;
    const usable = Math.max(1, rect.height - pad * 2);
    const ratio = 1 - (clientY - (rect.top + pad)) / usable;
    const clamped = Math.max(0, Math.min(1, ratio));
    onChange(Math.round(clamped * 100) / 100);
  };

  const pct = muted ? 0 : Math.round(value * 100);
  const trackHeight = 120;
  const activeMeterPct = muted ? 0 : Math.min(100, Math.max(0, meterPct));

  return (
    <div className="flex flex-col items-center gap-1.5 select-none">
      {/* Numeric readout */}
      <div className="h-4 flex items-center justify-center gap-1 font-mono tabular-nums text-[11px] font-semibold">
        {lockedByIem ? (
          <span
            title="Locked at 100% by Discord IEM Pad so screen share stays loud — adjust IEM Pad in Full Mixer to lower ear volume"
            className="inline-flex items-center gap-0.5 px-1.5 py-0 rounded bg-emerald-500/15 border border-emerald-400/35 text-[9.5px] text-emerald-300"
          >
            <Lock className="w-2.5 h-2.5" />
            IEM
          </span>
        ) : (
          <span className={muted ? "text-rose-400" : "text-zinc-200"}>
            {muted ? "Mute" : `${pct}%`}
          </span>
        )}
      </div>

      {/* Vertical track + embedded live level bar (inspired by classic Windows Volume Mixer) */}
      <div
        ref={railRef}
        role="slider"
        tabIndex={0}
        aria-label={ariaLabel}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={pct}
        aria-orientation="vertical"
        title={
          lockedByIem
            ? "Windows volume locked at 100% while Discord IEM Pad is active (saved level applies when IEM Pad is turned off)"
            : `${ariaLabel}: ${muted ? "Muted" : `${pct}%`}`
        }
        onKeyDown={(e) => {
          const step = e.shiftKey ? 0.01 : 0.05;
          if (e.key === "ArrowUp" || e.key === "ArrowRight") {
            e.preventDefault();
            onChange(Math.min(1, Math.round((value + step) * 100) / 100));
          } else if (e.key === "ArrowDown" || e.key === "ArrowLeft") {
            e.preventDefault();
            onChange(Math.max(0, Math.round((value - step) * 100) / 100));
          } else if (e.key === "Home") {
            e.preventDefault();
            onChange(0);
          } else if (e.key === "End") {
            e.preventDefault();
            onChange(1);
          }
        }}
        onPointerDown={(e) => {
          e.currentTarget.setPointerCapture(e.pointerId);
          setDragging(true);
          updateFromClientY(e.clientY);
        }}
        onPointerMove={(e) => {
          if (dragging) updateFromClientY(e.clientY);
        }}
        onPointerUp={() => setDragging(false)}
        onPointerCancel={() => setDragging(false)}
        className="relative w-10 h-[136px] flex items-center justify-center cursor-ns-resize group rounded focus:outline-none focus-visible:ring-2 focus-visible:ring-emerald-400/70"
      >
        {/* Subtle calibration ticks */}
        <div className="absolute inset-y-2 left-1 flex flex-col justify-between pointer-events-none">
          {[0, 1, 2, 3, 4].map((t) => (
            <div key={t} className="w-1.5 h-[1px] bg-white/15" />
          ))}
        </div>
        <div className="absolute inset-y-2 right-1 flex flex-col justify-between pointer-events-none">
          {[0, 1, 2, 3, 4].map((t) => (
            <div key={t} className="w-1.5 h-[1px] bg-white/15" />
          ))}
        </div>

        {/* Recessed rail with live audio activity bar + set-level bar */}
        <div
          className="relative w-[8px] rounded-full bg-[#090c12] border border-white/[0.09] shadow-inner overflow-hidden"
          style={{ height: `${trackHeight}px` }}
        >
          {/* Set volume fill */}
          <div
            className="absolute bottom-0 inset-x-0 rounded-full transition-[height] duration-75"
            style={{
              height: `${pct}%`,
              background: muted
                ? "rgba(113, 113, 122, 0.25)"
                : `linear-gradient(to top, ${accentColor}99, ${accentColor})`,
            }}
          />
          {/* Live audio VU shimmer clipped to volume */}
          {activeMeterPct > 2 && (
            <div
              className="absolute bottom-0 inset-x-0 bg-emerald-300/60 transition-[height] duration-75 pointer-events-none"
              style={{
                height: `${Math.min(pct, activeMeterPct)}%`,
              }}
            />
          )}
        </div>

        {/* Machined fader cap */}
        <div
          className={`absolute w-7 h-[14px] rounded-[4px] border transition-[bottom] duration-75 pointer-events-none flex items-center justify-center shadow-[0_2px_7px_rgba(0,0,0,0.65)] ${
            muted
              ? "bg-[#222631] border-rose-500/45"
              : "bg-gradient-to-b from-[#343b4c] to-[#1d222e] border-white/25 group-hover:border-white/50"
          }`}
          style={{
            bottom: `calc(8px + ${(pct / 100) * trackHeight}px - 7px)`,
          }}
        >
          <div
            className="w-3.5 h-[2px] rounded-full"
            style={{
              backgroundColor: muted ? "#fb7185" : accentColor,
            }}
          />
        </div>
      </div>

      {/* Classic bottom speaker mute button */}
      <button
        type="button"
        onClick={onToggleMute}
        aria-pressed={muted}
        aria-label={muted ? `Unmute ${ariaLabel}` : `Mute ${ariaLabel}`}
        title={muted ? `Unmute ${ariaLabel}` : `Mute ${ariaLabel}`}
        className={`w-8 h-8 rounded-lg flex items-center justify-center border transition-colors focus:outline-none focus-visible:ring-2 focus-visible:ring-emerald-400/70 ${
          muted
            ? "bg-rose-500/20 border-rose-400/45 text-rose-300 hover:bg-rose-500/30"
            : "bg-white/[0.04] border-white/[0.08] text-zinc-300 hover:bg-white/[0.09] hover:text-white"
        }`}
      >
        {muted ? (
          <VolumeX className="w-4 h-4" />
        ) : (
          <Volume2 className="w-4 h-4" />
        )}
      </button>
    </div>
  );
}

export default function VolumeMixerWindow({
  embedded = false,
  onClose,
  onOpenFullMixer,
}: {
  embedded?: boolean;
  onClose?: () => void;
  onOpenFullMixer?: () => void;
}) {
  const [state, setState] = useState<RouterState | null>(null);
  const [meters, setMeters] = useState<RouterMeterSnapshot>({
    strip_db: {},
    stream_master_db: -90,
    vod_master_db: -90,
    ducking_active: false,
    obs_live_clients: 0,
    obs_vod_clients: 0,
    active_app_taps: 0,
    stream_cable_active: false,
  });
  const [windowVisible, setWindowVisible] = useState(
    embedded || (typeof document !== "undefined" ? document.visibilityState === "visible" : true)
  );

  const stateRef = useRef<RouterState | null>(null);
  stateRef.current = state;
  const activeMutationsRef = useRef(0);
  const mutationSeqRef = useRef(0);
  const lastLocalEditMsRef = useRef(0);
  const stripPersistTimersRef = useRef<Map<string, number>>(new Map());
  const pendingStripsRef = useRef<Map<string, StripConfig>>(new Map());
  const masterPersistTimerRef = useRef<number | null>(null);
  const pendingMasterRef = useRef<RouterState | null>(null);

  const canRunRuntime = isInteractiveRuntime();

  const discardPendingPersists = useCallback(() => {
    const stripTimers = stripPersistTimersRef.current;
    for (const timer of stripTimers.values()) {
      clearTimeout(timer);
    }
    stripTimers.clear();
    pendingStripsRef.current.clear();
    if (masterPersistTimerRef.current !== null) {
      clearTimeout(masterPersistTimerRef.current);
      masterPersistTimerRef.current = null;
    }
    pendingMasterRef.current = null;
  }, []);

  const flushPendingPersists = useCallback(() => {
    const stripTimers = stripPersistTimersRef.current;
    const pendingStrips = pendingStripsRef.current;
    for (const timer of stripTimers.values()) {
      clearTimeout(timer);
    }
    stripTimers.clear();
    for (const strip of pendingStrips.values()) {
      invoke("update_router_strip", { strip, persist: true }).catch(() => {});
    }
    pendingStrips.clear();

    if (masterPersistTimerRef.current !== null) {
      clearTimeout(masterPersistTimerRef.current);
      masterPersistTimerRef.current = null;
    }
    const pendingMaster = pendingMasterRef.current;
    if (pendingMaster) {
      pendingMasterRef.current = null;
      invoke("update_router_master", {
        monitorMasterVolume: pendingMaster.monitor_master_volume,
        streamMasterVolume: pendingMaster.stream_master_volume,
        monitorMasterMuted: pendingMaster.monitor_master_muted,
        streamPrivacyShield: pendingMaster.stream_privacy_shield,
        previewStreamInHeadphones: pendingMaster.preview_stream_in_headphones,
        autoDuckEnabled: pendingMaster.auto_duck_enabled,
        persist: true,
      }).catch(() => {});
    }
  }, []);

  const handleClose = useCallback(() => {
    flushPendingPersists();
    if (embedded && onClose) {
      onClose();
      return;
    }
    invoke("hide_volume_mixer").catch(() => {});
  }, [embedded, onClose, flushPendingPersists]);

  const handleCloseRef = useRef(handleClose);
  handleCloseRef.current = handleClose;

  const handleOpenFullMixer = useCallback(() => {
    flushPendingPersists();
    if (embedded && onOpenFullMixer) {
      onOpenFullMixer();
      return;
    }
    invoke("open_main_router").catch(() => {});
  }, [embedded, onOpenFullMixer, flushPendingPersists]);

  // Load initial snapshot + listen for cross-window sync & tray visibility events
  useEffect(() => {
    if (!canRunRuntime) return;
    let cancelled = false;

    const loadInstant = () => {
      const seqBefore = mutationSeqRef.current;
      invoke<RouterState>("get_router_state_instant")
        .catch(() => invoke<RouterState>("refresh_router_apps"))
        .then((st) => {
          if (
            !cancelled &&
            activeMutationsRef.current === 0 &&
            mutationSeqRef.current === seqBefore
          ) {
            stateRef.current = st;
            setState(st);
          }
        })
        .catch(() => {});
    };

    loadInstant();

    const unlistenState = listen<RouterState>("router-state-updated", (ev) => {
      if (cancelled) return;
      if (
        activeMutationsRef.current > 0 ||
        Date.now() - lastLocalEditMsRef.current < 350
      ) {
        return;
      }
      stateRef.current = ev.payload;
      setState(ev.payload);
    });

    const unlistenVis = !embedded
      ? listen<boolean>("volume-mixer-visibility", (ev) => {
          if (cancelled) return;
          setWindowVisible(ev.payload);
          if (ev.payload) {
            loadInstant();
          } else {
            flushPendingPersists();
          }
        })
      : Promise.resolve(() => {});

    const unlistenBackup = listen("backup-restored", () => {
      if (cancelled) return;
      discardPendingPersists();
      loadInstant();
    });

    const onDocVisibility = () => {
      if (embedded) return;
      const visible = document.visibilityState === "visible";
      setWindowVisible(visible);
      if (visible) {
        loadInstant();
      } else {
        flushPendingPersists();
      }
    };
    document.addEventListener("visibilitychange", onDocVisibility);

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        handleCloseRef.current();
      }
    };
    window.addEventListener("keydown", onKeyDown);

    return () => {
      cancelled = true;
      flushPendingPersists();
      document.removeEventListener("visibilitychange", onDocVisibility);
      window.removeEventListener("keydown", onKeyDown);
      unlistenState.then((f) => f()).catch(() => {});
      unlistenVis.then((f) => f()).catch(() => {});
      unlistenBackup.then((f) => f()).catch(() => {});
    };
  }, [canRunRuntime, embedded, flushPendingPersists, discardPendingPersists]);

  // Poll live meters & instant snapshot ONLY while visible (0% CPU while hidden in tray)
  useEffect(() => {
    if (!canRunRuntime || !windowVisible) return;
    let cancelled = false;
    let meterInFlight = false;
    let stateInFlight = false;

    const meterTimer = setInterval(() => {
      if (cancelled || meterInFlight) return;
      meterInFlight = true;
      invoke<RouterMeterSnapshot>("get_router_meters")
        .then((snap) => {
          if (!cancelled) setMeters(snap);
        })
        .catch(() => {})
        .finally(() => {
          meterInFlight = false;
        });
    }, 75);

    const syncTimer = setInterval(() => {
      if (
        cancelled ||
        stateInFlight ||
        activeMutationsRef.current > 0 ||
        Date.now() - lastLocalEditMsRef.current < 800
      ) {
        return;
      }
      stateInFlight = true;
      const seqBefore = mutationSeqRef.current;
      invoke<RouterState>("get_router_state_instant")
        .then((st) => {
          if (
            !cancelled &&
            activeMutationsRef.current === 0 &&
            mutationSeqRef.current === seqBefore
          ) {
            stateRef.current = st;
            setState(st);
          }
        })
        .catch(() => {})
        .finally(() => {
          stateInFlight = false;
        });
    }, 2000);

    return () => {
      cancelled = true;
      clearInterval(meterTimer);
      clearInterval(syncTimer);
    };
  }, [canRunRuntime, windowVisible]);

  const pushStripMonitor = async (nextStrip: StripConfig, persist: boolean) => {
    const base = stateRef.current;
    if (!base) return;
    const seq = ++mutationSeqRef.current;
    activeMutationsRef.current += 1;
    lastLocalEditMsRef.current = Date.now();
    const optimistic: RouterState = {
      ...base,
      strips: base.strips.map((s) => (s.id === nextStrip.id ? nextStrip : s)),
    };
    stateRef.current = optimistic;
    setState(optimistic);

    const prevTimer = stripPersistTimersRef.current.get(nextStrip.id);
    if (prevTimer !== undefined) {
      clearTimeout(prevTimer);
      stripPersistTimersRef.current.delete(nextStrip.id);
    }
    if (persist) {
      pendingStripsRef.current.delete(nextStrip.id);
    } else {
      pendingStripsRef.current.set(nextStrip.id, nextStrip);
      const timer = window.setTimeout(() => {
        stripPersistTimersRef.current.delete(nextStrip.id);
        const latest = pendingStripsRef.current.get(nextStrip.id);
        if (!latest) return;
        pendingStripsRef.current.delete(nextStrip.id);
        invoke("update_router_strip", { strip: latest, persist: true }).catch(() => {});
      }, 250);
      stripPersistTimersRef.current.set(nextStrip.id, timer);
    }

    try {
      const saved = await invoke<RouterState>("update_router_strip", {
        strip: nextStrip,
        persist,
      });
      if (mutationSeqRef.current === seq) {
        stateRef.current = saved;
        setState(saved);
      }
    } catch {
      // Next instant sync will reconcile state cleanly
    } finally {
      activeMutationsRef.current = Math.max(0, activeMutationsRef.current - 1);
    }
  };

  const pushMasterMonitor = async (
    patch: Partial<Pick<RouterState, "monitor_master_volume" | "monitor_master_muted">>,
    persist: boolean
  ) => {
    const base = stateRef.current;
    if (!base) return;
    const seq = ++mutationSeqRef.current;
    activeMutationsRef.current += 1;
    lastLocalEditMsRef.current = Date.now();
    const merged: RouterState = { ...base, ...patch };
    stateRef.current = merged;
    setState(merged);

    if (masterPersistTimerRef.current !== null) {
      clearTimeout(masterPersistTimerRef.current);
      masterPersistTimerRef.current = null;
    }
    if (persist) {
      pendingMasterRef.current = null;
    } else {
      pendingMasterRef.current = merged;
      masterPersistTimerRef.current = window.setTimeout(() => {
        masterPersistTimerRef.current = null;
        const latest = pendingMasterRef.current;
        if (!latest) return;
        pendingMasterRef.current = null;
        invoke("update_router_master", {
          monitorMasterVolume: latest.monitor_master_volume,
          streamMasterVolume: latest.stream_master_volume,
          monitorMasterMuted: latest.monitor_master_muted,
          streamPrivacyShield: latest.stream_privacy_shield,
          previewStreamInHeadphones: latest.preview_stream_in_headphones,
          autoDuckEnabled: latest.auto_duck_enabled,
          persist: true,
        }).catch(() => {});
      }, 250);
    }

    try {
      const saved = await invoke<RouterState>("update_router_master", {
        monitorMasterVolume: merged.monitor_master_volume,
        streamMasterVolume: merged.stream_master_volume,
        monitorMasterMuted: merged.monitor_master_muted,
        streamPrivacyShield: merged.stream_privacy_shield,
        previewStreamInHeadphones: merged.preview_stream_in_headphones,
        autoDuckEnabled: merged.auto_duck_enabled,
        persist,
      });
      if (mutationSeqRef.current === seq) {
        stateRef.current = saved;
        setState(saved);
      }
    } catch {
      // Next instant sync will reconcile state cleanly
    } finally {
      activeMutationsRef.current = Math.max(0, activeMutationsRef.current - 1);
    }
  };

  const deviceName = state?.monitor_device_name || "Headphones / Speakers";
  const discordIemActive = Boolean(state?.discord_iem_mode);
  const discordBoostStrips = state?.discord_iem_boost_strips ?? [];

  // Compute aggregate live peak across channels for the Device column meter
  const maxStripDb = state
    ? state.strips.reduce((acc, s) => {
        if (s.monitor_muted) return acc;
        const db = meters.strip_db[s.id] ?? -90;
        return Math.max(acc, db);
      }, -90)
    : -90;

  return (
    <div
      className={`${
        embedded ? "w-[560px] h-[368px] rounded-xl shadow-2xl" : "w-screen h-screen"
      } bg-[#0e121a] text-zinc-100 border border-white/[0.11] flex flex-col overflow-hidden select-none`}
    >
      {/* Compact Draggable Window Header */}
      <div
        data-tauri-drag-region={!embedded ? "" : undefined}
        className="h-10 px-3.5 bg-[#141925] border-b border-white/[0.08] flex items-center justify-between gap-3 flex-shrink-0"
      >
        <div
          data-tauri-drag-region={!embedded ? "" : undefined}
          className="flex items-center gap-2 min-w-0"
        >
          <Volume2 className="w-4 h-4 text-emerald-400 flex-shrink-0" />
          <span className="text-xs font-bold text-zinc-100 whitespace-nowrap shrink-0">
            Volume Mixer
          </span>
          <span className="text-zinc-600 text-xs" aria-hidden="true">
            ·
          </span>
          <span
            className="text-[11px] text-zinc-400 truncate"
            title={deviceName}
          >
            {deviceName}
          </span>
        </div>

        <div className="flex items-center gap-1.5 flex-shrink-0">
          <button
            type="button"
            onClick={handleOpenFullMixer}
            className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-md text-[11px] font-medium text-zinc-300 hover:text-white hover:bg-white/[0.07] transition-colors whitespace-nowrap shrink-0"
            title="Open full Audio Router & stream mix inside Streamer Kit"
          >
            <SlidersHorizontal className="w-3 h-3 text-indigo-400" />
            Full Mixer
          </button>
          <button
            type="button"
            onClick={handleClose}
            aria-label="Close Volume Mixer"
            title="Close (Esc)"
            className="w-7 h-7 rounded-md flex items-center justify-center text-zinc-400 hover:text-white hover:bg-white/[0.08] transition-colors"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>
      </div>

      {/* Classic sndvol-inspired Two-Section Body: Device | Channels */}
      {!state ? (
        <div className="flex-1 flex items-center justify-center text-xs text-zinc-400">
          Loading your audio channels...
        </div>
      ) : (
        <div className="flex-1 flex min-h-0">
          {/* Left Section: Master Listening Device ("Device") */}
          <div className="w-[116px] flex-shrink-0 border-r border-white/[0.08] bg-[#111621]/70 px-3 py-2.5 flex flex-col justify-between">
            <div className="space-y-1.5">
              <div className="text-[10.5px] font-medium text-zinc-500">
                Device
              </div>
              <div className="flex flex-col items-center text-center gap-0.5">
                <div className="w-7 h-7 rounded-lg bg-emerald-500/12 border border-emerald-400/25 flex items-center justify-center text-emerald-300">
                  <Headphones className="w-3.5 h-3.5" />
                </div>
                <div className="text-[11.5px] font-semibold text-zinc-100 leading-tight whitespace-nowrap pt-0.5">
                  Headset
                </div>
                <div
                  className="text-[10px] text-zinc-500 truncate w-full"
                  title={deviceName}
                >
                  Your Audio
                </div>
              </div>
            </div>

            <MiniVerticalFader
              ariaLabel="Headset master volume"
              value={state.monitor_master_volume}
              muted={state.monitor_master_muted}
              meterPct={dbToMeterPercent(maxStripDb)}
              accentColor="#34d399"
              onChange={(v) =>
                void pushMasterMonitor(
                  {
                    monitor_master_volume: v,
                    monitor_master_muted: false,
                  },
                  false
                )
              }
              onToggleMute={() =>
                void pushMasterMonitor(
                  {
                    monitor_master_muted: !state.monitor_master_muted,
                  },
                  true
                )
              }
            />
          </div>

          {/* Right Section: Per-Channel Listening Sliders ("Channels") */}
          <div className="flex-1 px-3.5 py-2.5 flex flex-col justify-between min-w-0">
            <div className="flex items-center justify-between gap-2">
              <div className="text-[10.5px] font-medium text-zinc-500">
                Channels · What You Hear
              </div>
              {discordIemActive ? (
                <div
                  className="flex items-center gap-1 text-[10px] text-emerald-300/90 font-medium truncate"
                  title="Discord IEM Pad is active; protected channels stay at 100% for Discord while your headset DAC is padded"
                >
                  <Lock className="w-2.5 h-2.5 flex-shrink-0" />
                  <span>IEM Pad -{Math.round(state.discord_iem_pad_db ?? 18)} dB</span>
                </div>
              ) : (
                <div className="text-[10px] text-zinc-500 whitespace-nowrap">
                  Scroll or drag
                </div>
              )}
            </div>

            <div className="grid grid-cols-4 gap-2 pt-1.5">
              {state.strips.map((strip) => {
                const meta = STRIP_META[strip.id] ?? {
                  title: strip.label,
                  icon: Volume2,
                  accent: "#34d399",
                };
                const Icon = meta.icon;
                const appSummary = summarizeStripApps(
                  strip.id,
                  state.available_apps
                );
                const meterPct = dbToMeterPercent(
                  meters.strip_db[strip.id] ?? -90
                );
                const isIemLocked =
                  discordIemActive && discordBoostStrips.includes(strip.id);

                return (
                  <div
                    key={strip.id}
                    className="flex flex-col items-center justify-between gap-1.5 px-1"
                  >
                    <div className="w-full flex flex-col items-center text-center gap-0.5 min-w-0">
                      <div
                        className="w-7 h-7 rounded-lg flex items-center justify-center border border-white/[0.09]"
                        style={{
                          backgroundColor: `${meta.accent}18`,
                          color: meta.accent,
                        }}
                      >
                        <Icon className="w-3.5 h-3.5" />
                      </div>
                      <div className="text-[11.5px] font-semibold text-zinc-100 leading-tight whitespace-nowrap truncate max-w-full pt-0.5">
                        {meta.title}
                      </div>
                      <div
                        className={`text-[10px] truncate w-full ${
                          appSummary === "No apps"
                            ? "text-zinc-600"
                            : "text-zinc-400"
                        }`}
                        title={appSummary}
                      >
                        {appSummary}
                      </div>
                    </div>

                    <MiniVerticalFader
                      ariaLabel={`${meta.title} volume`}
                      value={strip.monitor_volume}
                      muted={strip.monitor_muted}
                      meterPct={meterPct}
                      accentColor={meta.accent}
                      lockedByIem={isIemLocked}
                      onChange={(v) =>
                        void pushStripMonitor(
                          {
                            ...strip,
                            monitor_volume: v,
                            monitor_muted: false,
                          },
                          false
                        )
                      }
                      onToggleMute={() =>
                        void pushStripMonitor(
                          {
                            ...strip,
                            monitor_muted: !strip.monitor_muted,
                          },
                          true
                        )
                      }
                    />
                  </div>
                );
              })}
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
