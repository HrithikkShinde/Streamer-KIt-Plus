import React, { useEffect, useRef, useState } from "react";
import {
  isInteractiveRuntime,
  safeInvoke as invoke,
  safeListen as listen,
} from "../utils/tauriBridge";

const IS_LINUX =
  typeof navigator !== "undefined" && /linux/i.test(navigator.userAgent);
import {
  Headphones,
  Radio,
  Gamepad2,
  MessageCircle,
  Music2,
  Globe,
  Plus,
  X,
  VolumeX,
  RefreshCw,
  Copy,
  Check,
  ShieldAlert,
  Sliders,
  Cable,
  Disc3,
  Mic,
  ExternalLink,
  Tag,
  Search,
  Wrench,
  Volume2,
  Lock,
  HelpCircle,
  ChevronDown,
  ChevronRight,
  ArrowRight,
} from "lucide-react";
import type {
  AvailableAppInfo,
  RouterMeterSnapshot,
  RouterState,
  StripConfig,
} from "../types";

const BROWSER_APP_KEYS = new Set([
  "chrome.exe",
  "msedge.exe",
  "brave.exe",
  "firefox.exe",
  "opera.exe",
  "vivaldi.exe",
  "arc.exe",
]);
const IEM_PAD_PRESETS = [12, 18, 24, 30] as const;
const DISCORD_LOCKABLE_STRIPS: ReadonlyArray<{ id: string; label: string }> = [
  { id: "browser", label: "Browser" },
  { id: "game", label: "Game" },
  { id: "music", label: "Music" },
];

const STRIP_META: Record<
  string,
  {
    shortTitle: string;
    icon: typeof Gamepad2;
    accent: string;
  }
> = {
  game: {
    shortTitle: "Game",
    icon: Gamepad2,
    accent: "#38bdf8",
  },
  voice: {
    shortTitle: "Voice Chat",
    icon: MessageCircle,
    accent: "#818cf8",
  },
  music: {
    shortTitle: "Music",
    icon: Music2,
    accent: "#34d399",
  },
  browser: {
    shortTitle: "Browser",
    icon: Globe,
    accent: "#fb923c",
  },
};

function dbToPercent(db: number): number {
  const clamped = Math.max(-58, Math.min(0, db));
  return ((clamped + 58) / 58) * 100;
}

/** 18-segment vertical micro-LED VU meter running between the two precision faders */
function SegmentedLedMeter({ pct }: { pct: number }) {
  const segments = 18;
  return (
    <div className="flex flex-col-reverse justify-between h-[184px] py-1 px-0.5 select-none">
      {Array.from({ length: segments }).map((_, idx) => {
        const threshold = ((idx + 1) / segments) * 100;
        const lit = pct >= threshold - 2;
        const color =
          idx >= 15
            ? lit
              ? "bg-amber-400 shadow-[0_0_6px_rgba(251,191,36,0.7)]"
              : "bg-white/[0.05]"
            : idx >= 11
            ? lit
              ? "bg-cyan-400 shadow-[0_0_5px_rgba(34,211,238,0.6)]"
              : "bg-white/[0.05]"
            : lit
            ? "bg-emerald-400 shadow-[0_0_5px_rgba(52,211,153,0.55)]"
            : "bg-white/[0.05]";
        return (
          <div
            key={idx}
            className={`w-1.5 h-[5px] rounded-[1.5px] transition-colors duration-75 ${color}`}
          />
        );
      })}
    </div>
  );
}

/** Sleek studio hardware rail fader with machined cap, pointer capture, and scroll-wheel fine tune */
function StudioPrecisionFader({
  label,
  kind,
  value,
  muted,
  onChange,
  onToggleMute,
}: {
  label: string;
  kind: "monitor" | "stream";
  value: number;
  muted: boolean;
  onChange: (next: number) => void;
  onToggleMute: () => void;
}) {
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
      onChangeRef.current(Math.max(0, Math.min(1, valueRef.current + step)));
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
    onChange(Math.max(0, Math.min(1, ratio)));
  };

  const pct = muted ? 0 : Math.round(value * 100);
  const isMon = kind === "monitor";
  const Icon = isMon ? Headphones : Radio;

  return (
    <div className="flex flex-col items-center gap-2 select-none">
      <div
        className={`text-[11px] font-mono font-semibold tracking-tight h-4 leading-4 ${
          muted
            ? "text-rose-400"
            : isMon
            ? "text-emerald-300"
            : "text-indigo-300"
        }`}
      >
        {muted ? "MUTE" : `${pct}%`}
      </div>

      <div
        ref={railRef}
        role="slider"
        tabIndex={0}
        aria-label={isMon ? "Monitor volume" : "Stream volume"}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={pct}
        aria-orientation="vertical"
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
        className="relative w-10 h-[184px] flex items-center justify-center cursor-ns-resize group focus:outline-none focus-visible:ring-2 focus-visible:ring-indigo-400/70 rounded"
      >
        <div className="absolute inset-y-2 left-0.5 flex flex-col justify-between pointer-events-none">
          {[0, 1, 2, 3, 4].map((t) => (
            <div key={t} className="w-1.5 h-[1px] bg-white/15" />
          ))}
        </div>
        <div className="absolute inset-y-2 right-0.5 flex flex-col justify-between pointer-events-none">
          {[0, 1, 2, 3, 4].map((t) => (
            <div key={t} className="w-1.5 h-[1px] bg-white/15" />
          ))}
        </div>

        <div className="relative w-[6px] h-[168px] rounded-full bg-[#080a0f] border border-white/[0.08] shadow-inner overflow-hidden">
          <div
            className={`absolute bottom-0 inset-x-0 rounded-full transition-[height] duration-75 ${
              muted
                ? "bg-zinc-600/30"
                : isMon
                ? "bg-gradient-to-t from-emerald-600 to-emerald-400"
                : "bg-gradient-to-t from-indigo-600 to-[#7c8cff]"
            }`}
            style={{ height: `${pct}%` }}
          />
        </div>

        <div
          className={`absolute w-7 h-[15px] rounded-[4px] border transition-[bottom] duration-75 pointer-events-none flex items-center justify-center shadow-[0_3px_8px_rgba(0,0,0,0.65)] ${
            muted
              ? "bg-[#222631] border-rose-500/40"
              : "bg-gradient-to-b from-[#343b4c] to-[#1e2330] border-white/25 group-hover:border-white/45"
          }`}
          style={{
            bottom: `calc(8px + ${(pct / 100) * 168}px - 7.5px)`,
          }}
        >
          <div
            className={`w-4 h-[2px] rounded-full ${
              muted
                ? "bg-rose-400"
                : isMon
                ? "bg-emerald-400 shadow-[0_0_6px_#34d399]"
                : "bg-indigo-400 shadow-[0_0_6px_#818cf8]"
            }`}
          />
        </div>
      </div>

      <button
        type="button"
        onClick={onToggleMute}
        className={`w-9 h-8 rounded-lg border flex items-center justify-center transition ${
          muted
            ? "bg-rose-500/20 border-rose-500/45 text-rose-400 shadow-[0_0_10px_rgba(244,63,94,0.18)]"
            : isMon
            ? "bg-[#161b26] hover:bg-emerald-500/15 border-white/10 text-emerald-400"
            : "bg-[#161b26] hover:bg-indigo-500/15 border-white/10 text-indigo-400"
        }`}
        title={
          isMon
            ? muted
              ? "Unmute in Headphones"
              : "Mute in Headphones (Stream still hears)"
            : muted
            ? "Unmute on Stream"
            : "Mute on Stream (You still hear)"
        }
      >
        {muted ? <VolumeX className="w-3.5 h-3.5" /> : <Icon className="w-3.5 h-3.5" />}
      </button>

      <span className="text-[9px] font-bold uppercase tracking-widest text-zinc-500">
        {label}
      </span>
    </div>
  );
}

let routerStateCache: RouterState | null = null;

export function clearRouterStateCache(): void {
  routerStateCache = null;
}

export default function RouterPanel() {
  const [state, setState] = useState<RouterState | null>(() => routerStateCache);
  const [initError, setInitError] = useState<string | null>(null);
  const [initRetrySeq, setInitRetrySeq] = useState(0);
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
  const [openPickerStrip, setOpenPickerStrip] = useState<string | null>(null);
  const [pickerSearch, setPickerSearch] = useState("");
  const [refreshingApps, setRefreshingApps] = useState(false);
  const [connectOpen, setConnectOpen] = useState(false);
  const [iemDrawerOpen, setIemDrawerOpen] = useState(false);
  const [showIemExplain, setShowIemExplain] = useState(true);
  const [iemBusy, setIemBusy] = useState(false);
  const [iemError, setIemError] = useState<string | null>(null);
  const [setupMode, setSetupMode] = useState<"cable" | "browser" | "obs">("cable");
  const [customLabelInput, setCustomLabelInput] = useState("Stream Audio");
  const [provisioningDriver, setProvisioningDriver] = useState(false);
  const [syncingCable, setSyncingCable] = useState(false);
  const [renamingCable, setRenamingCable] = useState(false);
  const [renameFeedback, setRenameFeedback] = useState<{
    ok: boolean;
    msg: string;
  } | null>(null);
  const [audioUrls, setAudioUrls] = useState<[string, string, string]>([
    "http://127.0.0.1:17890/overlay/stream-audio",
    "http://127.0.0.1:17890/overlay/vod-audio",
    "http://127.0.0.1:17890/overlay/music-audio",
  ]);
  const [obsPort, setObsPort] = useState(4455);
  const [obsPassword, setObsPassword] = useState("");
  const [obsBusy, setObsBusy] = useState(false);
  const [obsBanner, setObsBanner] = useState<{ ok: boolean; msg: string } | null>(
    null
  );
  const [copied, setCopied] = useState<string | null>(null);
  const copyTimerRef = useRef<number | null>(null);
  const activeMutationsRef = useRef(0);
  const mutationSeqRef = useRef(0);
  const lastLocalEditMsRef = useRef(0);
  const stripPersistTimersRef = useRef<Map<string, number>>(new Map());
  const pendingStripsRef = useRef<Map<string, StripConfig>>(new Map());
  const masterPersistTimerRef = useRef<number | null>(null);
  const pendingMasterRef = useRef<RouterState | null>(null);
  const iemPadTimerRef = useRef<number | null>(null);
  const pendingIemRef = useRef<{
    enabled: boolean;
    padDb: number;
    boostStrips: string[];
  } | null>(null);
  const stateRef = useRef<RouterState | null>(state);
  stateRef.current = state;
  const isMountedRef = useRef(true);
  const appsRefreshInFlightRef = useRef(false);
  const customLabelDirtyRef = useRef(false);
  const openPickerRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    isMountedRef.current = true;
    return () => {
      isMountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    if (!openPickerStrip) return;
    const onDocDown = (e: MouseEvent) => {
      if (openPickerRef.current && !openPickerRef.current.contains(e.target as Node)) {
        setOpenPickerStrip(null);
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setOpenPickerStrip(null);
      }
    };
    document.addEventListener("mousedown", onDocDown);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("mousedown", onDocDown);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [openPickerStrip]);

  const applyRouterState = (st: RouterState) => {
    routerStateCache = st;
    stateRef.current = st;
    setState(st);
    setInitError(null);
    setObsPort(st.obs_ws_port || 4455);
    if (st.custom_cable_label && !customLabelDirtyRef.current) {
      setCustomLabelInput(st.custom_cable_label);
    }
  };

  const refreshRouter = async () => {
    const st = await invoke<RouterState>("refresh_audio_router");
    if (isMountedRef.current) {
      applyRouterState(st);
    }
  };

  const refreshRouterApps = async () => {
    if (appsRefreshInFlightRef.current) return;
    appsRefreshInFlightRef.current = true;
    if (isMountedRef.current) {
      setRefreshingApps(true);
    }
    const seqBefore = mutationSeqRef.current;
    try {
      let st: RouterState;
      try {
        st = await invoke<RouterState>("refresh_router_apps");
      } catch {
        st = await invoke<RouterState>("refresh_audio_router");
      }
      if (
        isMountedRef.current &&
        activeMutationsRef.current === 0 &&
        mutationSeqRef.current === seqBefore
      ) {
        applyRouterState(st);
      }
    } catch {
      // Background refresh failure is non-fatal; cached app list remains interactive.
    } finally {
      appsRefreshInFlightRef.current = false;
      if (isMountedRef.current) {
        setRefreshingApps(false);
      }
    }
  };

  const inDesktopRuntime = isInteractiveRuntime();

  useEffect(() => {
    if (!inDesktopRuntime) return;
    let cancelled = false;
    let meterInFlight = false;
    let sessionInFlight = false;

    // 1. Instant <1ms in-memory snapshot so the Mixer Console renders immediately on tab switch
    invoke<RouterState>("get_router_state_instant")
      .then((st) => {
        if (!cancelled) applyRouterState(st);
      })
      .catch(() => {
        // Older backend fallback handled by refresh_audio_router below
      });

    // 2. Non-blocking background Windows session & cable refresh
    invoke<RouterState>("refresh_audio_router")
      .then((st) => {
        if (!cancelled) applyRouterState(st);
      })
      .catch((e) => {
        if (!cancelled && !routerStateCache) {
          setInitError(String(e));
        }
      });

    invoke<[string, string, string]>("get_router_audio_urls")
      .then((urls) => {
        if (!cancelled) setAudioUrls(urls);
      })
      .catch(() => {});

    const meterTimer = setInterval(() => {
      if (cancelled || meterInFlight) return;
      if (typeof document !== "undefined" && document.hidden) return;
      meterInFlight = true;
      invoke<RouterMeterSnapshot>("get_router_meters")
        .then((snap) => {
          if (!cancelled) setMeters(snap);
        })
        .catch(() => {})
        .finally(() => {
          meterInFlight = false;
        });
    }, 65);

    const sessionTimer = setInterval(() => {
      if (
        cancelled ||
        sessionInFlight ||
        activeMutationsRef.current > 0 ||
        Date.now() - lastLocalEditMsRef.current < 800
      ) {
        return;
      }
      if (typeof document !== "undefined" && document.hidden) return;
      sessionInFlight = true;
      const seqBefore = mutationSeqRef.current;
      // Backend sync thread already refreshes Windows sessions every 500ms and hardware
      // caches periodically, so reading the in-memory snapshot avoids redundant CPAL probes.
      invoke<RouterState>("get_router_state_instant")
        .catch(() => invoke<RouterState>("refresh_router_apps"))
        .then((st) => {
          if (
            !cancelled &&
            activeMutationsRef.current === 0 &&
            mutationSeqRef.current === seqBefore
          ) {
            routerStateCache = st;
            stateRef.current = st;
            setState(st);
          }
        })
        .catch(() => {})
        .finally(() => {
          sessionInFlight = false;
        });
    }, 2500);

    const unlistenRouter = listen<RouterState>("router-state-updated", (ev) => {
      if (cancelled) return;
      if (
        activeMutationsRef.current > 0 ||
        Date.now() - lastLocalEditMsRef.current < 350
      ) {
        return;
      }
      applyRouterState(ev.payload);
    });

    const unlistenBackup = listen("backup-restored", () => {
      if (cancelled) return;
      for (const timer of stripPersistTimersRef.current.values()) {
        clearTimeout(timer);
      }
      stripPersistTimersRef.current.clear();
      pendingStripsRef.current.clear();
      if (masterPersistTimerRef.current !== null) {
        clearTimeout(masterPersistTimerRef.current);
        masterPersistTimerRef.current = null;
      }
      pendingMasterRef.current = null;
      if (iemPadTimerRef.current !== null) {
        clearTimeout(iemPadTimerRef.current);
        iemPadTimerRef.current = null;
      }
      pendingIemRef.current = null;
      customLabelDirtyRef.current = false;
      invoke<RouterState>("get_router_state_instant")
        .then((st) => {
          if (!cancelled) applyRouterState(st);
        })
        .catch(() => {});
    });

    return () => {
      cancelled = true;
      clearInterval(meterTimer);
      clearInterval(sessionTimer);
      unlistenRouter.then((f) => f()).catch(() => {});
      unlistenBackup.then((f) => f()).catch(() => {});
      if (copyTimerRef.current !== null) {
        clearTimeout(copyTimerRef.current);
        copyTimerRef.current = null;
      }
    };
  }, [inDesktopRuntime, initRetrySeq]);

  useEffect(() => {
    const stripTimers = stripPersistTimersRef.current;
    const pendingStrips = pendingStripsRef.current;
    return () => {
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
      if (iemPadTimerRef.current !== null) {
        clearTimeout(iemPadTimerRef.current);
        iemPadTimerRef.current = null;
      }
      const pendingIem = pendingIemRef.current;
      if (pendingIem) {
        pendingIemRef.current = null;
        invoke("update_discord_iem_mode", {
          enabled: pendingIem.enabled,
          padDb: pendingIem.padDb,
          boostStrips: pendingIem.boostStrips,
          persist: true,
        }).catch(() => {});
      }
    };
  }, []);

  const pushStrip = async (nextStrip: StripConfig, persist = true) => {
    const base = stateRef.current;
    if (!base) return;
    const seq = ++mutationSeqRef.current;
    activeMutationsRef.current += 1;
    lastLocalEditMsRef.current = Date.now();
    const optimistic: RouterState = {
      ...base,
      strips: base.strips.map((s) => (s.id === nextStrip.id ? nextStrip : s)),
    };
    routerStateCache = optimistic;
    stateRef.current = optimistic;
    setState(optimistic);
    const existingTimer = stripPersistTimersRef.current.get(nextStrip.id);
    if (existingTimer !== undefined) {
      clearTimeout(existingTimer);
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
        applyRouterState(saved);
      }
    } catch (e) {
      setRenameFeedback({ ok: false, msg: `Mixer update failed: ${String(e)}` });
      refreshRouter().catch(() => {});
    } finally {
      activeMutationsRef.current = Math.max(0, activeMutationsRef.current - 1);
    }
  };

  const assignApp = async (appKey: string, stripId: string | null) => {
    const seq = ++mutationSeqRef.current;
    activeMutationsRef.current += 1;
    lastLocalEditMsRef.current = Date.now();
    try {
      const saved = await invoke<RouterState>("assign_router_app", {
        appKey,
        stripId,
      });
      if (mutationSeqRef.current === seq) {
        applyRouterState(saved);
      }
      setOpenPickerStrip(null);
    } catch (e) {
      setRenameFeedback({ ok: false, msg: String(e) });
    } finally {
      activeMutationsRef.current = Math.max(0, activeMutationsRef.current - 1);
    }
  };

  const pushMaster = async (patch: Partial<RouterState>, persist = true) => {
    const base = stateRef.current;
    if (!base) return;
    const seq = ++mutationSeqRef.current;
    activeMutationsRef.current += 1;
    lastLocalEditMsRef.current = Date.now();
    const merged = { ...base, ...patch };
    stateRef.current = merged;
    routerStateCache = merged;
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
        applyRouterState(saved);
      }
    } catch (e) {
      setRenameFeedback({ ok: false, msg: `Master update failed: ${String(e)}` });
      refreshRouter().catch(() => {});
    } finally {
      activeMutationsRef.current = Math.max(0, activeMutationsRef.current - 1);
    }
  };

  const commitDiscordIemMode = async (
    enabled: boolean,
    padDb: number,
    boostStrips: string[],
    persist = true
  ) => {
    const current = stateRef.current;
    if (!current) return;
    if (iemPadTimerRef.current !== null) {
      clearTimeout(iemPadTimerRef.current);
      iemPadTimerRef.current = null;
    }
    pendingIemRef.current = null;
    const seq = ++mutationSeqRef.current;
    activeMutationsRef.current += 1;
    lastLocalEditMsRef.current = Date.now();
    setIemBusy(true);
    setIemError(null);
    const optimistic: RouterState = {
      ...current,
      discord_iem_mode: enabled,
      discord_iem_pad_db: padDb,
      discord_iem_boost_strips: boostStrips,
    };
    stateRef.current = optimistic;
    routerStateCache = optimistic;
    setState(optimistic);
    try {
      const saved = await invoke<RouterState>("update_discord_iem_mode", {
        enabled,
        padDb,
        boostStrips,
        persist,
      });
      if (mutationSeqRef.current === seq) {
        applyRouterState(saved);
      }
    } catch (e) {
      setIemError(String(e));
      refreshRouter().catch(() => {});
    } finally {
      setIemBusy(false);
      activeMutationsRef.current = Math.max(0, activeMutationsRef.current - 1);
    }
  };

  const scheduleDiscordIemPadDb = (nextPadDb: number) => {
    mutationSeqRef.current += 1;
    const current = stateRef.current;
    if (!current) return;
    const enabled = Boolean(current.discord_iem_mode);
    const boostStrips = current.discord_iem_boost_strips ?? ["browser"];
    lastLocalEditMsRef.current = Date.now();
    setIemError(null);
    const optimistic: RouterState = { ...current, discord_iem_pad_db: nextPadDb };
    stateRef.current = optimistic;
    routerStateCache = optimistic;
    setState(optimistic);
    pendingIemRef.current = { enabled, padDb: nextPadDb, boostStrips };
    if (iemPadTimerRef.current !== null) {
      clearTimeout(iemPadTimerRef.current);
    }
    iemPadTimerRef.current = window.setTimeout(() => {
      iemPadTimerRef.current = null;
      const latest = pendingIemRef.current;
      if (!latest) return;
      pendingIemRef.current = null;
      commitDiscordIemMode(latest.enabled, latest.padDb, latest.boostStrips, true).catch(
        () => {}
      );
    }, 90);
  };

  const handleSelectStreamCable = async (devName: string) => {
    try {
      const saved = await invoke<RouterState>("set_router_stream_cable", {
        deviceName: devName,
        customLabel: customLabelInput.trim() || "Stream Mix",
      });
      applyRouterState(saved);
    } catch (e) {
      setRenameFeedback({ ok: false, msg: String(e) });
    }
  };

  const handleInstallBundledDriver = async () => {
    if (provisioningDriver) return;
    setProvisioningDriver(true);
    setRenameFeedback(null);
    try {
      const saved = await invoke<RouterState>("install_bundled_stream_driver", {
        customName: customLabelInput.trim() || "Stream Audio",
      });
      applyRouterState(saved);
      setRenameFeedback({
        ok: true,
        msg: `Pre-installed and named '${customLabelInput.trim() || "Stream Audio"} (Streamer Kit)'! Select it under Audio Input Device in Meld Studio.`,
      });
    } catch (e) {
      setRenameFeedback({ ok: false, msg: String(e) });
    } finally {
      setProvisioningDriver(false);
    }
  };

  const handleRepairCableSync = async () => {
    if (syncingCable) return;
    setSyncingCable(true);
    setRenameFeedback(null);
    try {
      const msg = await invoke<string>("repair_virtual_cable_audio", {
        deviceName: state?.stream_output_device || null,
      });
      setRenameFeedback({ ok: true, msg });
      await refreshRouter();
    } catch (e) {
      setRenameFeedback({ ok: false, msg: String(e) });
    } finally {
      setSyncingCable(false);
    }
  };

  const handleRenameCableInWindows = async () => {
    const current = stateRef.current;
    if (!current || renamingCable) return;
    setRenameFeedback(null);
    const targetDev = current.stream_output_device;
    if (!targetDev) {
      setRenameFeedback({
        ok: false,
        msg: "Select your Stream Cable in the dropdown first (install free Hi-Fi Cable if you haven't yet).",
      });
      return;
    }
    setRenamingCable(true);
    try {
      const msg = await invoke<string>("rename_stream_cable_windows", {
        selectedDeviceName: targetDev,
        newCustomName: customLabelInput.trim() || "Stream Mix",
      });
      customLabelDirtyRef.current = false;
      setRenameFeedback({ ok: true, msg });
      await refreshRouter();
    } catch (e) {
      setRenameFeedback({ ok: false, msg: String(e) });
    } finally {
      setRenamingCable(false);
    }
  };

  const handleAutoSetupObs = async () => {
    if (obsBusy) return;
    setObsBusy(true);
    setObsBanner(null);
    try {
      const msg = await invoke<string>("auto_setup_obs_audio", {
        obsPort,
        password: obsPassword.trim() ? obsPassword.trim() : null,
      });
      setObsBanner({ ok: true, msg });
    } catch (e) {
      setObsBanner({ ok: false, msg: String(e) });
    } finally {
      setObsBusy(false);
    }
  };

  const copyUrl = (key: string, val: string) => {
    navigator.clipboard
      ?.writeText(val)
      .then(() => {
        setCopied(key);
        if (copyTimerRef.current !== null) clearTimeout(copyTimerRef.current);
        copyTimerRef.current = window.setTimeout(() => {
          copyTimerRef.current = null;
          setCopied(null);
        }, 1400);
      })
      .catch(() => {});
  };

  if (!inDesktopRuntime) {
    return (
      <div className="bg-[#131720] border border-white/10 rounded-xl p-6 space-y-2 text-zinc-200">
        <div className="flex items-center gap-2 text-sm font-bold">
          <Cable className="w-4 h-4 text-indigo-400" />
          Audio Router — Desktop Runtime Required
        </div>
        <p className="text-xs text-zinc-400">
          Launch Streamer Kit on Windows via <span className="font-mono text-zinc-200">npm run tauri dev</span> or the Windows installer to route per-app WASAPI audio sessions and manage your Stream Audio virtual cable.
        </p>
      </div>
    );
  }

  if (!state) {
    return (
      <div className="p-6 space-y-3 text-sm text-zinc-400">
        <div>Loading Mixer Console...</div>
        {initError && (
          <div className="rounded-lg border border-rose-500/35 bg-rose-500/10 p-3 text-xs text-rose-200 flex items-center justify-between gap-3">
            <span>{initError}</span>
            <button
              type="button"
              onClick={() => {
                setInitError(null);
                setInitRetrySeq((n) => n + 1);
              }}
              className="px-3 py-1 rounded bg-rose-500/25 hover:bg-rose-500/35 font-semibold text-white"
            >
              Retry
            </button>
          </div>
        )}
      </div>
    );
  }

  const dedupMap = new Map<string, AvailableAppInfo>();
  for (const app of state.available_apps) {
    const existing = dedupMap.get(app.app_key);
    if (!existing) {
      dedupMap.set(app.app_key, { ...app });
    } else if (app.has_audio_session && !existing.has_audio_session) {
      dedupMap.set(app.app_key, { ...app, has_audio_session: true });
    }
  }
  const uniqueAvailableApps: AvailableAppInfo[] = Array.from(
    dedupMap.values()
  ).sort((a, b) => {
    const aAudio = a.has_audio_session ? 1 : 0;
    const bAudio = b.has_audio_session ? 1 : 0;
    if (bAudio !== aAudio) return bAudio - aAudio;
    return a.display_name.localeCompare(b.display_name);
  });

  const cableLive = meters.stream_cable_active || state.stream_cable_active;
  const browserLive = meters.obs_live_clients > 0 || meters.obs_vod_clients > 0;
  const streamActive = cableLive || browserLive;
  const routedCount = uniqueAvailableApps.filter((a) => a.assigned_strip).length;

  const discordIemActive = Boolean(state.discord_iem_mode);
  const discordIemPadDb = state.discord_iem_pad_db ?? 18;
  const discordBoostStrips = state.discord_iem_boost_strips ?? ["browser"];
  const iemEp = state.iem_endpoint;
  const showIemPanel = iemDrawerOpen || discordIemActive;
  const unassignedBrowsers = uniqueAvailableApps.filter(
    (a) => BROWSER_APP_KEYS.has(a.app_key) && a.assigned_strip !== "browser"
  );
  const browserStripHasApps = uniqueAvailableApps.some(
    (a) => a.assigned_strip === "browser"
  );

  const hasPreinstalledStreamCable = state.cable_options.some(
    (o) => o.is_recommended_cable && !o.is_mic_cable && !o.is_headset
  );

  const monitorDeviceLower = state.monitor_device_name.trim().toLowerCase();
  const streamOutputLower = state.stream_output_device.trim().toLowerCase();
  const monitorIsVirtualCable =
    (streamOutputLower.length > 0 && monitorDeviceLower === streamOutputLower) ||
    monitorDeviceLower.includes("stream audio") ||
    monitorDeviceLower.includes("streamer kit") ||
    monitorDeviceLower.includes("cable input") ||
    monitorDeviceLower.includes("hi-fi cable") ||
    monitorDeviceLower.includes("hifi cable");

  return (
    <div className="max-w-[1120px] mx-auto space-y-4 text-zinc-100 select-none pb-6">
      {monitorIsVirtualCable && (
        <div className="rounded-lg border border-amber-500/40 bg-amber-500/10 px-4 py-3 text-xs text-amber-200 space-y-1">
          <div className="font-bold">
            Your Windows Default Playback Device is set to a virtual cable
          </div>
          <div>
            Your Windows Default Output is currently &quot;{state.monitor_device_name}&quot;,
            which is a virtual cable — that is why your headphones are silent. Switch Windows&apos;
            speaker output back to your real Headphones/Speakers (click the speaker icon in the
            taskbar → choose your headset), while keeping Stream Output on the virtual cable.
          </div>
        </div>
      )}

      {!hasPreinstalledStreamCable && (
        <div className="bg-indigo-500/15 border border-indigo-400/35 rounded-xl px-4 py-3 flex flex-col gap-2 text-xs">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div>
              <span className="font-bold text-indigo-200">
                1-Time Bundled Driver Setup:
              </span>{" "}
              <span className="text-zinc-300">
                Click once to silently install &amp; pre-name the bundled{" "}
                <strong>Stream Audio (Streamer Kit)</strong> virtual cable (keeps your Realtek headset untouched).
              </span>
            </div>
            <button
              type="button"
              disabled={provisioningDriver}
              onClick={handleInstallBundledDriver}
              className="px-3.5 py-1.5 rounded-lg bg-[#5b6ef5] hover:bg-[#4b5ee6] disabled:opacity-60 disabled:cursor-wait font-bold text-white"
            >
              {provisioningDriver
                ? "Installing Stream Audio Driver..."
                : "Install Stream Audio Driver"}
            </button>
          </div>
          {renameFeedback && (
            <div
              className={`text-[11px] rounded-lg px-2.5 py-1.5 border ${
                renameFeedback.ok
                  ? "bg-emerald-500/15 border-emerald-400/35 text-emerald-200"
                  : "bg-rose-500/15 border-rose-400/35 text-rose-200"
              }`}
            >
              {renameFeedback.msg}
            </div>
          )}
        </div>
      )}
      {/* TOP CONSOLE HEADER BAR */}
      <div className="bg-[#131720] border border-white/[0.08] rounded-xl px-4 py-3 flex flex-wrap items-center justify-between gap-3 shadow-lg">
        <div className="flex items-center gap-3 flex-wrap">
          <div className="flex items-center gap-2">
            <span className="text-sm font-extrabold tracking-wide text-white">
              AUDIO ROUTER
            </span>
            <span
              className={`inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full text-[10px] font-bold border ${
                streamActive
                  ? "bg-emerald-500/15 border-emerald-500/35 text-emerald-300"
                  : "bg-amber-500/10 border-amber-500/30 text-amber-300"
              }`}
            >
              <span
                className={`w-1.5 h-1.5 rounded-full ${
                  streamActive ? "bg-emerald-400 animate-pulse" : "bg-amber-400"
                }`}
              />
              {cableLive
                ? `Routing → ${state.custom_cable_label || "Stream Mix"}`
                : browserLive
                ? "Browser Stream Active"
                : "Select Stream Cable"}
            </span>
          </div>

          {/* Direct Stream Output Cable Dropdown */}
          <div className="flex items-center gap-1.5 bg-[#0c0f16] border border-white/10 rounded-lg px-2.5 py-1">
            <Cable className="w-3.5 h-3.5 text-indigo-400 flex-shrink-0" />
            <span className="text-[11px] text-zinc-400">Stream Out:</span>
            <select
              value={state.stream_output_device}
              onChange={(e) => handleSelectStreamCable(e.target.value)}
              className="bg-transparent text-xs font-semibold text-zinc-100 outline-none max-w-[230px] truncate"
            >
              <option value="" className="bg-[#131720] text-zinc-300">
                None (Browser Link Only)
              </option>
              {state.cable_options.map((opt) => (
                <option
                  key={opt.cpal_name}
                  value={opt.cpal_name}
                  disabled={opt.is_headset || opt.is_mic_cable}
                  className="bg-[#131720] text-zinc-100 disabled:text-zinc-600"
                >
                  {opt.display_label}
                </option>
              ))}
            </select>
          </div>
        </div>

        {/* Clean Action Controls */}
        <div className="flex items-center gap-2 flex-wrap">
          <button
            type="button"
            onClick={() => setIemDrawerOpen((v) => !v)}
            className={`flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-semibold border transition ${
              discordIemActive
                ? "bg-emerald-500/20 border-emerald-400/60 text-emerald-200 shadow-[0_0_12px_rgba(16,185,129,0.2)]"
                : showIemPanel
                ? "bg-indigo-500/20 border-indigo-400/50 text-indigo-200"
                : "bg-[#1a1f2c] hover:bg-[#22293a] border-white/10 text-zinc-300"
            }`}
            title="Attenuate boosted motherboard IEM output in dB while keeping Browser at 100% for loud Discord Screen Share"
          >
            <Volume2 className="w-3.5 h-3.5 text-emerald-400" />
            {discordIemActive
              ? `IEM Pad -${discordIemPadDb.toFixed(0)} dB`
              : "Discord IEM Pad"}
          </button>

          <button
            type="button"
            onClick={() =>
              pushMaster({
                preview_stream_in_headphones: !state.preview_stream_in_headphones,
              })
            }
            className={`flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-semibold border transition ${
              state.preview_stream_in_headphones
                ? "bg-cyan-500/20 border-cyan-400/60 text-cyan-200 shadow-[0_0_12px_rgba(34,211,238,0.18)]"
                : "bg-[#1a1f2c] hover:bg-[#22293a] border-white/10 text-zinc-300"
            }`}
            title="Temporarily listen to the exact Stream Mix in your headphones"
          >
            <Headphones className="w-3.5 h-3.5 text-cyan-400" />
            {state.preview_stream_in_headphones ? "Auditioning" : "Hear Stream"}
          </button>

          <button
            type="button"
            onClick={() =>
              pushMaster({ stream_privacy_shield: !state.stream_privacy_shield })
            }
            className={`flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-semibold border transition ${
              state.stream_privacy_shield
                ? "bg-rose-600 border-rose-400 text-white shadow-[0_0_14px_rgba(225,29,72,0.35)]"
                : "bg-[#1a1f2c] hover:bg-[#22293a] border-white/10 text-zinc-300"
            }`}
            title="Mute all desktop audio to Stream immediately"
          >
            <ShieldAlert className="w-3.5 h-3.5 text-rose-400" />
            {state.stream_privacy_shield ? "Stream Muted" : "Privacy Mute"}
          </button>

          <button
            type="button"
            onClick={() => setConnectOpen((v) => !v)}
            className={`flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-bold transition ${
              connectOpen
                ? "bg-indigo-500 text-white"
                : "bg-[#5b6ef5] hover:bg-[#4c5fe8] text-white"
            }`}
          >
            <Tag className="w-3.5 h-3.5" />
            Cable Setup &amp; Rename
          </button>
        </div>
      </div>

      {/* DISCORD STREAM / IEM HARDWARE PAD CONSOLE STRIP */}
      {showIemPanel && (
        <div
          className={`rounded-xl border px-4 py-3.5 space-y-3 text-xs shadow-xl transition ${
            discordIemActive
              ? "bg-[#11191f] border-emerald-500/40"
              : "bg-[#131720] border-white/[0.09]"
          }`}
        >
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div className="flex items-center gap-2.5 flex-wrap">
              <div className="w-7 h-7 rounded-lg bg-emerald-500/15 border border-emerald-400/30 flex items-center justify-center text-emerald-300">
                <Volume2 className="w-4 h-4" />
              </div>
              <div>
                <div className="flex items-center gap-2 flex-wrap">
                  <span className="font-bold text-white tracking-tight">
                    Discord Stream · IEM Headphone Pad
                  </span>
                  {iemEp?.hardware_volume_supported ? (
                    <span className="px-2 py-0.5 rounded-md bg-emerald-500/15 border border-emerald-500/30 text-[10px] font-semibold text-emerald-300">
                      Hardware DAC Pad (Pre-Loopback)
                    </span>
                  ) : (
                    <span className="px-2 py-0.5 rounded-md bg-amber-500/10 border border-amber-500/30 text-[10px] font-semibold text-amber-300">
                      Share App Window in Discord
                    </span>
                  )}
                </div>
                <div className="text-[11px] text-zinc-400">
                  Lowers your boosted{" "}
                  <span className="text-zinc-200 font-medium">
                    {iemEp?.device_name || state.monitor_device_name}
                  </span>{" "}
                  DAC directly in dB while keeping Discord-shared apps at 100% full loudness.
                </div>
              </div>
            </div>

            <div className="flex items-center gap-2">
              <button
                type="button"
                onClick={() => setShowIemExplain((v) => !v)}
                className="inline-flex items-center gap-1 px-2 py-1.5 rounded-lg bg-white/[0.04] hover:bg-white/[0.08] border border-white/10 text-[11px] font-medium text-zinc-300 transition"
                title="Explain what Discord IEM Pad does"
              >
                <HelpCircle className="w-3.5 h-3.5 text-emerald-300" />
                <span>How it works</span>
                {showIemExplain ? (
                  <ChevronDown className="w-3 h-3 text-zinc-400" />
                ) : (
                  <ChevronRight className="w-3 h-3 text-zinc-400" />
                )}
              </button>
              <button
                type="button"
                disabled={iemBusy}
                onClick={() =>
                  commitDiscordIemMode(
                    !discordIemActive,
                    discordIemPadDb,
                    discordBoostStrips,
                    true
                  )
                }
                className={`px-3.5 py-1.5 rounded-lg font-bold transition disabled:opacity-50 ${
                  discordIemActive
                    ? "bg-emerald-500 hover:bg-emerald-400 text-slate-950 shadow-[0_0_14px_rgba(16,185,129,0.3)]"
                    : "bg-[#5b6ef5] hover:bg-[#4b5ee6] text-white"
                }`}
              >
                {iemBusy
                  ? "Applying..."
                  : discordIemActive
                  ? "IEM Pad: ON (Restore Normal)"
                  : "Enable Discord IEM Pad"}
              </button>
              {!discordIemActive && (
                <button
                  type="button"
                  onClick={() => setIemDrawerOpen(false)}
                  className="p-1.5 rounded-lg text-zinc-400 hover:text-white hover:bg-white/5"
                  title="Close panel"
                >
                  <X className="w-3.5 h-3.5" />
                </button>
              )}
            </div>
          </div>

          {showIemExplain && (
            <div className="rounded-lg bg-[#0c0f16] border border-white/[0.07] p-3 space-y-2.5">
              <div className="grid grid-cols-1 md:grid-cols-2 gap-2.5 text-[11px] leading-relaxed">
                <div className="rounded-md bg-rose-500/[0.06] border border-rose-500/20 px-2.5 py-2">
                  <div className="font-bold text-rose-300 mb-0.5">The Problem</div>
                  <p className="text-zinc-300">
                    Sensitive IEMs or loud motherboard audio force you to turn your browser/app
                    volume way down. Discord grabs audio{" "}
                    <strong className="text-white">from that app volume</strong>, so your friends
                    hear a whisper-quiet stream—and turning it up hurts your ears.
                  </p>
                </div>

                <div className="rounded-md bg-emerald-500/[0.06] border border-emerald-500/20 px-2.5 py-2">
                  <div className="font-bold text-emerald-300 mb-0.5">How This Fixes It</div>
                  <p className="text-zinc-300">
                    Locks your shared app (like Browser) at{" "}
                    <strong className="text-white">100%</strong> so Discord captures loud, clear
                    sound—then lowers your{" "}
                    <strong className="text-white">headphone output afterward</strong> so it stays
                    comfortable in your ears (and boosts Voice Chat back up so friends stay clear).
                  </p>
                </div>
              </div>

              <div className="flex flex-wrap items-center gap-1.5 text-[10px] font-medium text-zinc-300 pt-0.5">
                <span className="px-2 py-0.5 rounded bg-indigo-500/15 border border-indigo-400/30 text-indigo-200">
                  1. Shared App locked at 100%
                </span>
                <ArrowRight className="w-3 h-3 text-zinc-500 flex-shrink-0" />
                <span className="px-2 py-0.5 rounded bg-emerald-500/15 border border-emerald-400/30 text-emerald-200">
                  2. Discord captures full loudness
                </span>
                <ArrowRight className="w-3 h-3 text-zinc-500 flex-shrink-0" />
                <span className="px-2 py-0.5 rounded bg-white/[0.06] border border-white/10 text-zinc-200">
                  3. Headphone output lowered (-{discordIemPadDb.toFixed(0)} dB) for your ears
                </span>
              </div>
            </div>
          )}

          <div className="grid grid-cols-1 md:grid-cols-12 gap-3 pt-1 border-t border-white/[0.06]">
            {/* Attenuation Slider & Presets */}
            <div className="md:col-span-7 bg-[#0c0f16] border border-white/[0.07] rounded-lg p-3 space-y-2">
              <div className="flex items-center justify-between gap-2">
                <span className="text-[11px] font-semibold text-zinc-300">
                  IEM Ear Attenuation
                </span>
                <div className="flex items-center gap-2 font-mono text-[11px]">
                  <span className="text-emerald-300 font-bold">
                    -{discordIemPadDb.toFixed(1)} dB
                  </span>
                  {iemEp && (
                    <span className="text-zinc-500">
                      {discordIemActive && iemEp.saved_normal_db != null
                        ? `Normal ${iemEp.saved_normal_db.toFixed(1)} dB → Now ${iemEp.current_db.toFixed(1)} dB (${iemEp.current_scalar_pct}%)`
                        : `DAC Now: ${iemEp.current_db.toFixed(1)} dB (${iemEp.current_scalar_pct}%)`}
                    </span>
                  )}
                </div>
              </div>

              <input
                type="range"
                min={0}
                max={40}
                step={0.5}
                value={discordIemPadDb}
                onChange={(e) => scheduleDiscordIemPadDb(parseFloat(e.target.value))}
                className="w-full accent-emerald-400 cursor-pointer"
              />

              <div className="flex items-center justify-between gap-2 flex-wrap">
                <div className="flex items-center gap-1.5">
                  {IEM_PAD_PRESETS.map((db) => {
                    const selected = Math.abs(discordIemPadDb - db) < 0.25;
                    return (
                      <button
                        key={db}
                        type="button"
                        onClick={() =>
                          commitDiscordIemMode(
                            discordIemActive,
                            db,
                            discordBoostStrips,
                            true
                          )
                        }
                        className={`px-2 py-0.5 rounded text-[10px] font-mono font-semibold border transition ${
                          selected
                            ? "bg-emerald-500/20 border-emerald-400/50 text-emerald-200"
                            : "bg-white/[0.04] border-white/10 text-zinc-400 hover:text-zinc-200"
                        }`}
                      >
                        -{db} dB
                      </button>
                    );
                  })}
                </div>
                <span className="text-[10px] text-zinc-500">
                  Auto-restores normal Windows volume on OFF or app exit
                </span>
              </div>
            </div>

            {/* Discord 100% Protected Strips */}
            <div className="md:col-span-5 bg-[#0c0f16] border border-white/[0.07] rounded-lg p-3 space-y-2 flex flex-col justify-between">
              <div className="space-y-2">
                <div className="flex items-center justify-between gap-2">
                  <span className="text-[11px] font-semibold text-zinc-300 flex items-center gap-1.5">
                    <Lock className="w-3 h-3 text-indigo-400" />
                    Lock at 100% for Discord Stream
                  </span>
                </div>
                <div className="flex items-center gap-1.5 flex-wrap">
                  {DISCORD_LOCKABLE_STRIPS.map((item) => {
                    const active = discordBoostStrips.includes(item.id);
                    return (
                      <button
                        key={item.id}
                        type="button"
                        onClick={() => {
                          const next = active
                            ? discordBoostStrips.filter((id) => id !== item.id)
                            : [...discordBoostStrips, item.id];
                          commitDiscordIemMode(
                            discordIemActive,
                            discordIemPadDb,
                            next,
                            true
                          );
                        }}
                        className={`px-2.5 py-1 rounded-md text-[11px] font-semibold border transition ${
                          active
                            ? "bg-indigo-500/25 border-indigo-400/60 text-indigo-200"
                            : "bg-white/[0.04] border-white/10 text-zinc-400 hover:text-zinc-200"
                        }`}
                      >
                        {item.label}
                      </button>
                    );
                  })}
                </div>

                {discordBoostStrips.includes("browser") &&
                  !browserStripHasApps &&
                  unassignedBrowsers.length > 0 && (
                    <div className="flex items-center gap-1.5 flex-wrap pt-0.5">
                      {unassignedBrowsers.slice(0, 2).map((br) => (
                        <button
                          key={br.app_key}
                          type="button"
                          onClick={() => assignApp(br.app_key, "browser")}
                          className="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-emerald-500/15 hover:bg-emerald-500/25 border border-emerald-400/35 text-[10px] font-semibold text-emerald-200"
                        >
                          <Plus className="w-3 h-3" />
                          Route {br.display_name} to Browser
                        </button>
                      ))}
                    </div>
                  )}
              </div>

              <div className="text-[10px] text-zinc-400 leading-snug">
                Keep YouTube / browser player at{" "}
                <strong className="text-zinc-200">100%</strong> and lower volume with the IEM Pad
                above — Voice Chat auto-rebalances so friends stay clear.
              </div>
            </div>
          </div>

          {iemError && (
            <div className="rounded-lg border border-rose-500/35 bg-rose-500/10 px-3 py-1.5 text-[11px] text-rose-200">
              {iemError}
            </div>
          )}
        </div>
      )}

      {/* STREAM CABLE SETUP & CUSTOM RENAMER DRAWER */}
      {connectOpen && (
        <div className="bg-[#131720] border border-indigo-500/30 rounded-xl p-4 space-y-3.5 text-xs shadow-xl">
          <div className="flex items-center justify-between border-b border-white/[0.07] pb-2.5">
            <div className="flex items-center gap-2 flex-wrap">
              <button
                type="button"
                onClick={() => setSetupMode("cable")}
                className={`px-3 py-1 rounded-lg font-bold transition ${
                  setupMode === "cable"
                    ? "bg-[#5b6ef5] text-white"
                    : "bg-white/[0.04] text-zinc-400 hover:text-zinc-200"
                }`}
              >
                Dedicated Stream Cable + Custom Name (Recommended)
              </button>
              <button
                type="button"
                onClick={() => setSetupMode("browser")}
                className={`px-3 py-1 rounded-lg font-bold transition ${
                  setupMode === "browser"
                    ? "bg-[#5b6ef5] text-white"
                    : "bg-white/[0.04] text-zinc-400 hover:text-zinc-200"
                }`}
              >
                Browser Link (Zero-Install Alternative)
              </button>
              <button
                type="button"
                onClick={() => setSetupMode("obs")}
                className={`px-3 py-1 rounded-lg font-bold transition ${
                  setupMode === "obs"
                    ? "bg-[#5b6ef5] text-white"
                    : "bg-white/[0.04] text-zinc-400 hover:text-zinc-200"
                }`}
              >
                OBS Studio
              </button>
            </div>
            <button
              type="button"
              onClick={() => setConnectOpen(false)}
              className="text-zinc-400 hover:text-white p-1"
            >
              <X className="w-4 h-4" />
            </button>
          </div>

          {setupMode === "cable" && (
            <div className="space-y-3">
              <div className="bg-[#0d1017] border border-indigo-400/20 rounded-lg px-3 py-2 flex flex-wrap items-center justify-between gap-2 text-[11px] text-zinc-300">
                <span>
                  <strong className="text-indigo-200">Dual-Cable Architecture:</strong>{" "}
                  <strong className="text-white">Stream Audio (Streamer Kit)</strong> carries your
                  separated Game / Music / Voice / Browser mix to OBS or Meld Studio, while{" "}
                  <strong className="text-white">Global Mic (Streamer Kit Mic)</strong> (managed in
                  the AI Mic tab) carries your voice independently into Discord, OBS &amp; games.
                </span>
              </div>
              <div className={IS_LINUX ? "grid grid-cols-1 gap-3.5" : "grid grid-cols-1 md:grid-cols-2 gap-3.5"}>
              {/* Step 1: Bundled Pre-Configured Stream Audio Driver */}
              <div className="bg-[#0d1017] border border-white/[0.07] rounded-xl p-3.5 space-y-2.5">
                <div className="font-bold text-emerald-300">
                  {IS_LINUX
                    ? "Linux PipeWire Stream Sink — Streamer Kit Stream Mix"
                    : 'Bundled Driver — "Stream Audio (Streamer Kit)"'}
                </div>
                <p className="text-[11px] text-zinc-400 leading-relaxed">
                  {IS_LINUX ? (
                    <>
                      Native PipeWire/PulseAudio virtual sink at 48 kHz (no driver install needed).
                      Capture <strong className="text-zinc-100">Monitor of Streamer Kit Stream Mix</strong> in OBS for your separated stream audio.
                    </>
                  ) : (
                    <>
                      Bundled directly inside <span className="font-mono text-zinc-300">drivers/</span> for your installer! Installs silently, keeps your headphones &amp; physical mic untouched, and pre-names the device{" "}
                      <strong className="text-zinc-100">Stream Audio (Streamer Kit)</strong> for OBS &amp; Meld Studio.
                    </>
                  )}
                </p>
                <div className="flex flex-wrap items-center gap-2 pt-0.5">
                  {!IS_LINUX && (
                    <>
                      <button
                        type="button"
                        disabled={provisioningDriver}
                        onClick={handleInstallBundledDriver}
                        className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-emerald-600 hover:bg-emerald-500 font-bold text-white"
                      >
                        <ExternalLink className="w-3.5 h-3.5" />
                        {provisioningDriver
                          ? "Provisioning..."
                          : hasPreinstalledStreamCable
                          ? "Re-Verify Driver & Name"
                          : "Install Bundled Driver"}
                      </button>
                      <button
                        type="button"
                        disabled={syncingCable}
                        onClick={handleRepairCableSync}
                        className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-cyan-500/15 hover:bg-cyan-500/25 border border-cyan-400/35 font-semibold text-cyan-200 disabled:opacity-50"
                        title="Force-match Playback & Recording endpoints to identical 48 kHz stereo and disable Enhancements/Exclusive Mode"
                      >
                        <Wrench className="w-3.5 h-3.5 text-cyan-300" />
                        {syncingCable ? "Syncing..." : "Fix 48kHz Sync"}
                      </button>
                    </>
                  )}
                  {IS_LINUX && (
                    <button
                      type="button"
                      onClick={() => invoke("open_sound_control_panel").catch(() => {})}
                      className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-white/10 hover:bg-white/15 font-semibold text-zinc-200"
                      title="Open Linux Sound Settings"
                    >
                      Sound Settings
                    </button>
                  )}
                  <button
                    type="button"
                    onClick={() => refreshRouter()}
                    className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-[#1a2030] hover:bg-[#232b40] border border-white/10 font-semibold text-zinc-200"
                  >
                    <RefreshCw className="w-3.5 h-3.5 text-indigo-400" />
                    Rescan
                  </button>
                </div>
              </div>

              {/* Step 2: Rename Cable to Anything Easy ("Stream Mix") — Windows only */}
              {!IS_LINUX && (
              <div className="bg-[#0d1017] border border-white/[0.07] rounded-xl p-3.5 space-y-2.5">
                <div className="font-bold text-cyan-300">
                  Step 2 — Give It a Clear Name (Shows Inside Meld Studio!)
                </div>
                <p className="text-[11px] text-zinc-400 leading-relaxed">
                  Rename &ldquo;Hi-Fi Cable&rdquo; directly in Windows so when you open{" "}
                  <strong>Meld Studio → + → Audio Input Device</strong>, it clearly says{" "}
                  <strong className="text-zinc-100">{customLabelInput || "Stream Mix"}</strong>:
                </p>

                <div className="flex items-center gap-1.5 flex-wrap">
                  {["Stream Mix", "Stream Audio", "Meld Stream"].map((preset) => (
                    <button
                      key={preset}
                      type="button"
                      onClick={() => {
                        customLabelDirtyRef.current = true;
                        setCustomLabelInput(preset);
                      }}
                      className={`px-2 py-0.5 rounded text-[10px] font-semibold border ${
                        customLabelInput === preset
                          ? "bg-cyan-500/20 border-cyan-400/40 text-cyan-200"
                          : "bg-white/5 border-white/10 text-zinc-400 hover:text-zinc-200"
                      }`}
                    >
                      {preset}
                    </button>
                  ))}
                </div>

                <div className="flex items-center gap-2">
                  <input
                    value={customLabelInput}
                    onChange={(e) => {
                      customLabelDirtyRef.current = true;
                      setCustomLabelInput(e.target.value);
                    }}
                    placeholder="e.g. Stream Mix"
                    className="flex-1 bg-[#151a25] border border-white/10 rounded-lg px-2.5 py-1.5 text-xs font-semibold text-white"
                  />
                  <button
                    type="button"
                    disabled={renamingCable}
                    onClick={handleRenameCableInWindows}
                    className="px-3 py-1.5 rounded-lg bg-[#5b6ef5] hover:bg-[#4b5ee6] font-bold text-white whitespace-nowrap disabled:opacity-50"
                  >
                    {renamingCable ? "Renaming..." : "Rename Cable"}
                  </button>
                  <button
                    type="button"
                    onClick={() => invoke("open_sound_control_panel").catch(() => {})}
                    className="px-2.5 py-1.5 rounded-lg bg-white/10 hover:bg-white/15 text-zinc-200 whitespace-nowrap"
                    title="Open classic Windows Sound Control Panel (mmsys.cpl)"
                  >
                    Sound Panel
                  </button>
                </div>

                {renameFeedback && (
                  <div
                    className={`text-[11px] leading-snug ${
                      renameFeedback.ok ? "text-emerald-300" : "text-amber-300"
                    }`}
                  >
                    {renameFeedback.msg}
                  </div>
                )}
              </div>
              )}
              </div>
            </div>
          )}

          {setupMode === "browser" && (
            <div className="grid grid-cols-1 md:grid-cols-2 gap-3.5">
              <div className="bg-[#0d1017] border border-white/[0.07] rounded-xl p-3.5 space-y-2">
                <div className="font-bold text-emerald-300">
                  Single Browser Layer (All Stream Audio)
                </div>
                <p className="text-[11px] text-zinc-400">
                  In Meld Studio: add Browser layer → paste URL → toggle ON{" "}
                  <strong className="text-zinc-200">&ldquo;Add an audio track for the source&rdquo;</strong>.
                </p>
                <div className="flex items-center justify-between gap-2 bg-[#151a25] px-2.5 py-1.5 rounded-lg border border-white/5">
                  <span className="font-mono text-[11px] text-indigo-300 truncate">
                    {audioUrls[0]}
                  </span>
                  <button
                    type="button"
                    onClick={() => copyUrl("meld-all", audioUrls[0])}
                    className="flex items-center gap-1 px-2.5 py-1 rounded bg-white/10 hover:bg-white/15 text-[11px] font-semibold"
                  >
                    {copied === "meld-all" ? (
                      <Check className="w-3 h-3 text-emerald-400" />
                    ) : (
                      <Copy className="w-3 h-3" />
                    )}
                    Copy
                  </button>
                </div>
              </div>

              <div className="bg-[#0d1017] border border-white/[0.07] rounded-xl p-3.5 space-y-2">
                <div className="font-bold text-cyan-300">
                  DMCA-Safe VOD Split (2 Browser Layers)
                </div>
                <div className="space-y-1.5">
                  <div className="flex items-center justify-between gap-2 bg-[#151a25] px-2.5 py-1 rounded-lg border border-white/5">
                    <span className="text-[11px] truncate">
                      <strong>Main (No Music):</strong>{" "}
                      <span className="font-mono text-cyan-300">{audioUrls[1]}</span>
                    </span>
                    <button
                      type="button"
                      onClick={() => copyUrl("meld-vod", audioUrls[1])}
                      className="px-2 py-0.5 rounded bg-white/10 hover:bg-white/15 text-[11px]"
                    >
                      {copied === "meld-vod" ? "Copied" : "Copy"}
                    </button>
                  </div>
                  <div className="flex items-center justify-between gap-2 bg-[#151a25] px-2.5 py-1 rounded-lg border border-white/5">
                    <span className="text-[11px] truncate">
                      <strong>Music Only:</strong>{" "}
                      <span className="font-mono text-emerald-300">{audioUrls[2]}</span>
                    </span>
                    <button
                      type="button"
                      onClick={() => copyUrl("meld-mus", audioUrls[2])}
                      className="px-2 py-0.5 rounded bg-white/10 hover:bg-white/15 text-[11px]"
                    >
                      {copied === "meld-mus" ? "Copied" : "Copy"}
                    </button>
                  </div>
                </div>
              </div>
            </div>
          )}

          {setupMode === "obs" && (
            <div className="flex flex-wrap items-center justify-between gap-3 bg-[#0d1017] border border-white/[0.07] rounded-xl p-3.5">
              <div className="text-[11px] text-zinc-400">
                In OBS Studio: either add your renamed <strong>{customLabelInput || "Stream Mix"}</strong> under{" "}
                <strong>Audio Input Capture</strong>, or use 1-Click WebSocket Setup:
              </div>
              <div className="flex items-center gap-2">
                <input
                  type="password"
                  value={obsPassword}
                  onChange={(e) => setObsPassword(e.target.value)}
                  placeholder="OBS Password (optional)"
                  className="bg-[#151a25] border border-white/10 rounded-lg px-2.5 py-1.5 text-xs"
                />
                <button
                  type="button"
                  onClick={handleAutoSetupObs}
                  disabled={obsBusy}
                  className="px-3.5 py-1.5 rounded-lg bg-[#5b6ef5] hover:bg-[#4a5de6] font-bold text-white"
                >
                  {obsBusy ? "Connecting..." : "1-Click Setup OBS"}
                </button>
              </div>
              {obsBanner && (
                <div
                  className={`w-full text-[11px] pt-1 ${
                    obsBanner.ok ? "text-emerald-300" : "text-amber-300"
                  }`}
                >
                  {obsBanner.msg}
                </div>
              )}
            </div>
          )}
        </div>
      )}

      {/* UNIFIED HARDWARE MIXING CONSOLE CHASSIS */}
      <div className="bg-[#121620] border border-white/[0.09] rounded-2xl shadow-2xl grid grid-cols-1 md:grid-cols-2 lg:grid-cols-5 divide-y md:divide-y-0 lg:divide-x divide-white/[0.06]">
        {state.strips.map((strip) => {
          const meta = STRIP_META[strip.id] ?? STRIP_META.game;
          const Icon = meta.icon;
          const addedApps = uniqueAvailableApps.filter(
            (a) => a.assigned_strip === strip.id
          );
          const pickableApps = uniqueAvailableApps.filter(
            (a) => a.assigned_strip !== strip.id
          );
          const meterPct = dbToPercent(meters.strip_db[strip.id] ?? -90);
          const pickerOpen = openPickerStrip === strip.id;

          return (
            <div
              key={strip.id}
              className="relative p-4 flex flex-col justify-between gap-3.5 hover:bg-white/[0.01] transition"
            >
              {/* Strip Header */}
              <div className="space-y-2.5">
                <div className="flex items-center justify-between gap-1.5">
                  <div className="flex items-center gap-1.5 min-w-0">
                    <div
                      className="w-6 h-6 rounded-lg flex items-center justify-center flex-shrink-0 border border-white/10"
                      style={{
                        backgroundColor: `${meta.accent}18`,
                        color: meta.accent,
                      }}
                    >
                      <Icon className="w-3.5 h-3.5" />
                    </div>
                    <span className="text-[12.5px] font-bold tracking-tight text-zinc-100 whitespace-nowrap">
                      {meta.shortTitle}
                    </span>
                  </div>

                  <button
                    type="button"
                    onClick={() => {
                      if (!pickerOpen) {
                        setPickerSearch("");
                        setOpenPickerStrip(strip.id);
                        void refreshRouterApps();
                      } else {
                        setOpenPickerStrip(null);
                      }
                    }}
                    className="flex items-center gap-1 px-2 py-0.5 rounded-md bg-white/[0.06] hover:bg-white/[0.12] border border-white/10 text-[10px] font-bold text-zinc-200 transition flex-shrink-0"
                    title="Select a running app for this channel"
                  >
                    <Plus className="w-3 h-3 text-indigo-400" />
                    App
                  </button>
                </div>

                {/* Compact Recessed App Chip Tray */}
                <div className="min-h-[52px] max-h-[68px] overflow-y-auto rounded-lg bg-[#0b0e15] border border-white/[0.06] px-2 py-1.5 flex flex-wrap items-center gap-1">
                  {addedApps.length === 0 ? (
                    <span className="w-full text-center text-[10px] text-zinc-600 font-medium">
                      Empty — click + App
                    </span>
                  ) : (
                    addedApps.map((app) => (
                      <span
                        key={app.app_key}
                        className="inline-flex items-center gap-1.5 pl-2 pr-1.5 py-0.5 rounded-md bg-[#181e2c] border border-white/10 text-[10px] font-semibold text-zinc-200 max-w-full"
                      >
                        <span
                          className="w-1.5 h-1.5 rounded-full flex-shrink-0"
                          style={{ backgroundColor: meta.accent }}
                        />
                        <span className="truncate">{app.display_name}</span>
                        <button
                          type="button"
                          onClick={() => assignApp(app.app_key, null)}
                          className="text-zinc-500 hover:text-rose-400 ml-0.5"
                          title="Remove app"
                        >
                          <X className="w-2.5 h-2.5" />
                        </button>
                      </span>
                    ))
                  )}
                </div>

                {/* Floating App Picker Menu */}
                {pickerOpen && (
                  <div
                    ref={openPickerRef}
                    className={`absolute ${
                      strip.id === "browser" ? "right-2" : "left-2"
                    } w-[232px] max-w-[calc(100vw-2rem)] top-[46px] z-30 bg-[#171c28] border border-white/15 rounded-xl shadow-2xl p-2 space-y-1.5`}
                  >
                    <div className="flex items-center justify-between px-1.5 py-0.5 border-b border-white/[0.07]">
                      <span className="text-[10px] font-bold uppercase tracking-wider text-zinc-400">
                        Running Apps ({pickableApps.length})
                      </span>
                      <div className="flex items-center gap-1">
                        <button
                          type="button"
                          onClick={() => {
                            void refreshRouterApps();
                          }}
                          disabled={refreshingApps}
                          className="p-1 text-zinc-400 hover:text-white disabled:opacity-60"
                          title={refreshingApps ? "Scanning running apps..." : "Rescan running apps"}
                        >
                          <RefreshCw
                            className={`w-3 h-3 ${
                              refreshingApps ? "animate-spin text-indigo-400" : ""
                            }`}
                          />
                        </button>
                        <button
                          type="button"
                          onClick={() => setOpenPickerStrip(null)}
                          className="p-1 text-zinc-400 hover:text-white"
                        >
                          <X className="w-3 h-3" />
                        </button>
                      </div>
                    </div>

                    {pickableApps.length > 4 && (
                      <div className="relative">
                        <Search className="w-3 h-3 text-zinc-500 absolute left-2 top-1/2 -translate-y-1/2 pointer-events-none" />
                        <input
                          value={pickerSearch}
                          onChange={(e) => setPickerSearch(e.target.value)}
                          placeholder="Filter apps..."
                          className="w-full bg-[#0e121b] border border-white/10 rounded-lg pl-6 pr-2 py-1 text-[11px] text-zinc-100 placeholder:text-zinc-500 outline-none focus:border-indigo-400/50"
                        />
                      </div>
                    )}

                    {pickableApps.length === 0 ? (
                      <div className="text-[11px] text-zinc-500 px-2 py-3 text-center">
                        No other running apps detected.
                      </div>
                    ) : (
                      <div className="max-h-52 overflow-y-auto space-y-0.5 pr-0.5">
                        {pickableApps
                          .filter((a) => {
                            const q = pickerSearch.trim().toLowerCase();
                            return (
                              !q ||
                              a.display_name.toLowerCase().includes(q) ||
                              a.app_key.toLowerCase().includes(q)
                            );
                          })
                          .map((app) => (
                            <button
                              key={app.app_key}
                              type="button"
                              onClick={() => assignApp(app.app_key, strip.id)}
                              className="w-full px-2 py-1.5 rounded-lg hover:bg-indigo-500/20 text-left flex items-center justify-between gap-2 text-[11px] text-zinc-200 transition"
                            >
                              <div className="flex items-center gap-2 min-w-0">
                                <span
                                  className={`w-1.5 h-1.5 rounded-full flex-shrink-0 ${
                                    app.has_audio_session
                                      ? "bg-emerald-400 shadow-[0_0_5px_#34d399]"
                                      : "bg-zinc-600"
                                  }`}
                                  title={
                                    app.has_audio_session
                                      ? "Active Windows audio session (playing or recently played sound)"
                                      : "Open app with no active audio stream right now — still routes automatically once it plays"
                                  }
                                />
                                <span className="truncate font-medium">
                                  {app.display_name}
                                </span>
                              </div>
                              {app.assigned_strip ? (
                                <span className="text-[9px] px-1.5 py-0.5 rounded bg-white/5 text-zinc-400 capitalize flex-shrink-0">
                                  {app.assigned_strip}
                                </span>
                              ) : app.has_audio_session ? (
                                <span className="text-[9px] px-1.5 py-0.5 rounded bg-emerald-500/10 text-emerald-300 font-semibold flex-shrink-0">
                                  Audio
                                </span>
                              ) : null}
                            </button>
                          ))}
                      </div>
                    )}
                    <div className="flex items-center gap-2.5 px-1.5 pt-1 border-t border-white/[0.06] text-[9.5px] text-zinc-500">
                      <span className="inline-flex items-center gap-1">
                        <span className="w-1.5 h-1.5 rounded-full bg-emerald-400" />
                        Active audio
                      </span>
                      <span className="inline-flex items-center gap-1">
                        <span className="w-1.5 h-1.5 rounded-full bg-zinc-600" />
                        Silent (auto-routes on sound)
                      </span>
                    </div>
                  </div>
                )}
              </div>

              {/* Precision Dual Faders + Center Segmented LED Meter */}
              {discordIemActive && discordBoostStrips.includes(strip.id) && (
                <div
                  className="flex items-center justify-center gap-1 px-2 py-0.5 rounded-md bg-emerald-500/15 border border-emerald-400/35 text-[10px] font-semibold text-emerald-200"
                  title="Windows session locked at 100% for loud Discord Screen Share; use IEM Pad above to lower ear volume"
                >
                  <Lock className="w-2.5 h-2.5 text-emerald-300" />
                  Discord 100% · Controlled by IEM Pad
                </div>
              )}
              <div className="flex items-center justify-center gap-2 py-1">
                <StudioPrecisionFader
                  label="You"
                  kind="monitor"
                  value={strip.monitor_volume}
                  muted={strip.monitor_muted}
                  onChange={(v) =>
                    pushStrip(
                      {
                        ...strip,
                        monitor_volume: v,
                        monitor_muted: false,
                      },
                      false
                    )
                  }
                  onToggleMute={() =>
                    pushStrip({ ...strip, monitor_muted: !strip.monitor_muted })
                  }
                />

                <SegmentedLedMeter pct={meterPct} />

                <StudioPrecisionFader
                  label="Stream"
                  kind="stream"
                  value={strip.stream_volume}
                  muted={strip.stream_muted || state.stream_privacy_shield}
                  onChange={(v) =>
                    pushStrip(
                      {
                        ...strip,
                        stream_volume: v,
                        stream_muted: false,
                      },
                      false
                    )
                  }
                  onToggleMute={() =>
                    pushStrip({ ...strip, stream_muted: !strip.stream_muted })
                  }
                />
              </div>

              {/* Crisp Footer VOD Pill */}
              <button
                type="button"
                onClick={() =>
                  pushStrip({ ...strip, vod_enabled: !strip.vod_enabled })
                }
                className={`w-full py-1.5 px-2.5 rounded-lg border text-[10px] font-bold flex items-center justify-center gap-1.5 transition ${
                  strip.vod_enabled
                    ? "bg-white/[0.03] border-white/[0.08] text-zinc-300 hover:border-white/20"
                    : "bg-amber-500/10 border-amber-500/30 text-amber-300"
                }`}
                title="Toggle whether this channel is saved in VODs when using VOD Split mode"
              >
                <Disc3 className="w-3 h-3" />
                {strip.vod_enabled ? "Saved in VOD" : "Excluded from VOD"}
              </button>
            </div>
          );
        })}

        {/* RECESSED MASTER OUTPUT SECTION */}
        <div className="p-4 flex flex-col justify-between gap-3.5 bg-[#0d1018] rounded-b-2xl lg:rounded-bl-none lg:rounded-r-2xl">
          <div className="space-y-2.5">
            <div className="flex items-center justify-between gap-1.5">
              <div className="flex items-center gap-1.5">
                <div className="w-6 h-6 rounded-lg bg-indigo-500/20 border border-indigo-400/25 text-indigo-300 flex items-center justify-center flex-shrink-0">
                  <Sliders className="w-3.5 h-3.5" />
                </div>
                <span className="text-[12.5px] font-bold tracking-tight text-white whitespace-nowrap">
                  Master Bus
                </span>
              </div>
              <span className="text-[10px] font-mono px-1.5 py-0.5 rounded bg-white/[0.05] text-zinc-400 whitespace-nowrap flex-shrink-0">
                {routedCount} app{routedCount === 1 ? "" : "s"}
              </span>
            </div>

            <div className="min-h-[52px] rounded-lg bg-[#080a0f] border border-white/[0.05] px-2.5 py-1.5 flex flex-col justify-center gap-1 text-[10px]">
              <div className="text-zinc-400 truncate" title={state.monitor_device_name}>
                🎧 {state.monitor_device_name}
              </div>
              <div className="flex items-center gap-1.5 text-zinc-500">
                <Mic className="w-3 h-3 text-indigo-400 flex-shrink-0" />
                <span
                  className={
                    meters.ducking_active
                      ? "text-cyan-300 font-semibold"
                      : "text-zinc-500"
                  }
                >
                  {meters.ducking_active
                    ? "Auto-Ducking Music (-8dB)"
                    : "AI Mic Separate on Cable"}
                </span>
              </div>
            </div>
          </div>

          <div className="flex items-center justify-center gap-2 py-1">
            <StudioPrecisionFader
              label="Headset"
              kind="monitor"
              value={state.monitor_master_volume}
              muted={state.monitor_master_muted}
              onChange={(v) =>
                pushMaster(
                  {
                    monitor_master_volume: v,
                    monitor_master_muted: false,
                  },
                  false
                )
              }
              onToggleMute={() =>
                pushMaster({
                  monitor_master_muted: !state.monitor_master_muted,
                })
              }
            />

            <SegmentedLedMeter pct={dbToPercent(meters.stream_master_db)} />

            <StudioPrecisionFader
              label="Stream"
              kind="stream"
              value={Math.min(1, state.stream_master_volume)}
              muted={state.stream_privacy_shield}
              onChange={(v) =>
                pushMaster(
                  {
                    stream_master_volume: v,
                    stream_privacy_shield: false,
                  },
                  false
                )
              }
              onToggleMute={() =>
                pushMaster({
                  stream_privacy_shield: !state.stream_privacy_shield,
                })
              }
            />
          </div>

          <button
            type="button"
            onClick={() =>
              pushMaster({ auto_duck_enabled: !state.auto_duck_enabled })
            }
            className={`w-full py-1.5 px-2.5 rounded-lg border text-[10px] font-bold transition ${
              state.auto_duck_enabled
                ? "bg-cyan-500/12 border-cyan-500/30 text-cyan-300"
                : "bg-white/[0.03] border-white/[0.08] text-zinc-500 hover:text-zinc-300"
            }`}
            title="Automatically lower Music volume on Stream whenever you talk into your Mic"
          >
            {state.auto_duck_enabled
              ? "Auto-Duck Music: ON"
              : "Auto-Duck Music: OFF"}
          </button>
        </div>
      </div>
    </div>
  );
}
