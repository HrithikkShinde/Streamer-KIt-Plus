import React, { useEffect, useMemo, useRef, useState } from "react";
import { isInteractiveRuntime, safeInvoke as invoke, safeListen as listen } from "../utils/tauriBridge";
import {
  Play,
  Square,
  Star,
  Search,
  RotateCcw,
  Radio,
  Mic,
  Headphones,
  X,
  Save,
  Sparkles,
  Lock,
  Info,
  Wrench,
  Activity,
  RefreshCw,
  Tag,
  Cable,
  ExternalLink,
} from "lucide-react";
import { biquadMagDb } from "../utils/eqMath";

const IS_LINUX =
  typeof navigator !== "undefined" && /linux/i.test(navigator.userAgent);
import type {
  AudioDeviceInfo,
  AudioRecoveryEvent,
  HwMicStatus,
  MicDspSettings,
  MicMeterSnapshot,
  PersistedMicProfile,
  SonarMicPreset,
} from "../types";

const DOT_COLORS = [
  "#a855f7",
  "#6366f1",
  "#3b82f6",
  "#06b6d4",
  "#10b981",
  "#eab308",
  "#f97316",
  "#ec4899",
  "#ef4444",
  "#fb923c",
];

const GRAPH_FREQS = [20, 50, 100, 200, 500, 1000, 2000, 5000, 10000, 20000];
const LOG_MIN = Math.log10(18);
const LOG_MAX = Math.log10(22000);

function isDedicatedMicCableName(name: string): boolean {
  const low = name.trim().toLowerCase();
  if (!low || low.includes("16ch") || low.includes("16 ch")) return false;
  if (
    low.includes("hi-fi") ||
    low.includes("hifi") ||
    low.includes("stream audio") ||
    low.includes("stream mix") ||
    low.includes("streammix") ||
    low.includes("streamerkit-streammix") ||
    low.includes("(streamer kit)") ||
    low.includes("(streamer kit stream)")
  ) {
    return false;
  }
  return (
    low.includes("streamer kit mic") ||
    low.includes("streamer_kit_mic") ||
    low.includes("streamerkit-mic") ||
    low.includes("vb-audio virtual cable") ||
    low.includes("cable input") ||
    low.includes("cable output")
  );
}

function isStreamAudioCableName(name: string): boolean {
  const low = name.trim().toLowerCase();
  if (!low || isDedicatedMicCableName(low)) return false;
  return (
    low.includes("stream audio") ||
    low.includes("stream mix") ||
    low.includes("streammix") ||
    low.includes("streamerkit-streammix") ||
    low.includes("hi-fi") ||
    low.includes("hifi") ||
    low.includes("(streamer kit)") ||
    low.includes("(streamer kit stream)")
  );
}

function freqToX(freq: number, width: number) {
  const f = Math.max(18, Math.min(22000, freq));
  return ((Math.log10(f) - LOG_MIN) / (LOG_MAX - LOG_MIN)) * width;
}

function xToFreq(x: number, width: number) {
  const ratio = Math.max(0, Math.min(1, x / width));
  return Math.pow(10, LOG_MIN + ratio * (LOG_MAX - LOG_MIN));
}

function dbToY(db: number, height: number) {
  const clamped = Math.max(-14, Math.min(14, db));
  return ((14 - clamped) / 28) * height;
}

function yToDb(y: number, height: number) {
  const ratio = Math.max(0, Math.min(1, y / height));
  return Math.max(-12, Math.min(12, 14 - ratio * 28));
}

function InfoPopoverCard({
  title,
  summary,
  detail,
  sweetSpot,
  align = "left",
}: {
  title: string;
  summary: string;
  detail: string;
  sweetSpot: string;
  align?: "left" | "center" | "right";
}) {
  const [hovered, setHovered] = useState(false);
  const [pinned, setPinned] = useState(false);
  const wrapRef = useRef<HTMLDivElement>(null);
  const open = hovered || pinned;

  useEffect(() => {
    if (!pinned) return;
    const onDocDown = (e: MouseEvent) => {
      if (wrapRef.current && !wrapRef.current.contains(e.target as Node)) {
        setPinned(false);
      }
    };
    document.addEventListener("mousedown", onDocDown);
    return () => document.removeEventListener("mousedown", onDocDown);
  }, [pinned]);

  const posClass =
    align === "right"
      ? "right-0"
      : align === "center"
      ? "left-1/2 -translate-x-1/2"
      : "left-0";

  return (
    <div
      ref={wrapRef}
      className="relative inline-flex items-center"
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
    >
      <button
        type="button"
        onClick={(e) => {
          e.preventDefault();
          e.stopPropagation();
          setPinned((v) => !v);
        }}
        className={`w-4 h-4 rounded-full flex items-center justify-center transition ${
          open
            ? "bg-indigo-500/30 text-cyan-300 ring-1 ring-cyan-400/50"
            : "bg-white/[0.06] text-zinc-400 hover:text-cyan-300 hover:bg-white/[0.12]"
        }`}
        aria-label={`About ${title}`}
      >
        <Info className="w-3 h-3" />
      </button>

      {open && (
        <div
          onClick={(e) => e.stopPropagation()}
          className={`absolute ${posClass} top-6 z-40 w-72 rounded-xl bg-[#111520] border border-indigo-400/35 shadow-[0_14px_36px_rgba(0,0,0,0.75)] p-3.5 space-y-2 text-left normal-case tracking-normal pointer-events-auto`}
        >
          <div className="flex items-center justify-between gap-2">
            <span className="text-xs font-bold text-white">{title}</span>
            {pinned && (
              <button
                type="button"
                onClick={() => setPinned(false)}
                className="text-zinc-400 hover:text-white"
              >
                <X className="w-3 h-3" />
              </button>
            )}
          </div>
          <p className="text-[11px] leading-relaxed text-zinc-200">{summary}</p>
          <p className="text-[10.5px] leading-relaxed text-zinc-400">{detail}</p>
          <div className="pt-1 border-t border-white/[0.08]">
            <span className="inline-block text-[10px] font-semibold text-emerald-300 bg-emerald-500/10 border border-emerald-500/25 rounded-md px-2 py-0.5">
              Sweet Spot: {sweetSpot}
            </span>
          </div>
        </div>
      )}
    </div>
  );
}

function SonarToggle({
  checked,
  onChange,
  disabled = false,
}: {
  checked: boolean;
  onChange: (v: boolean) => void;
  disabled?: boolean;
}) {
  return (
    <button
      type="button"
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className={`relative w-10 h-5 rounded-full transition-colors flex-shrink-0 ${
        disabled ? "opacity-40 cursor-not-allowed" : "cursor-pointer"
      } ${checked ? "bg-[#5b6ef5]" : "bg-[#3b404d]"}`}
    >
      <span
        className={`absolute top-0.5 left-0.5 w-4 h-4 rounded-full bg-white shadow transition-transform ${
          checked ? "translate-x-5" : "translate-x-0"
        }`}
      />
    </button>
  );
}

interface MicInitCache {
  presets: SonarMicPreset[];
  settings: MicDspSettings;
  inputs: AudioDeviceInfo[];
  outputs: AudioDeviceInfo[];
  selectedInput: string;
  selectedOutput: string;
  autoStartMic: boolean;
  favorites: string[];
}

let micInitCache: MicInitCache | null = null;

export function clearMicInitCache(): void {
  micInitCache = null;
}

export default function MicPanel() {
  const [presets, setPresets] = useState<SonarMicPreset[]>(() => micInitCache?.presets ?? []);
  const [settings, setSettings] = useState<MicDspSettings | null>(
    () => micInitCache?.settings ?? null
  );
  const [inputs, setInputs] = useState<AudioDeviceInfo[]>(() => micInitCache?.inputs ?? []);
  const [outputs, setOutputs] = useState<AudioDeviceInfo[]>(() => micInitCache?.outputs ?? []);
  const [selectedInput, setSelectedInput] = useState(() => micInitCache?.selectedInput ?? "");
  const [selectedOutput, setSelectedOutput] = useState(
    () => micInitCache?.selectedOutput ?? "None (Metering Only)"
  );
  const [autoStartMic, setAutoStartMic] = useState(() => micInitCache?.autoStartMic ?? false);
  const [favorites, setFavorites] = useState<string[]>(
    () =>
      micInitCache?.favorites ?? [
        "Clarity High Pitch",
        "Flat",
        "Alias Pro - Boom Arm",
        "Broadcast Low Pitch",
      ]
  );
  const [initRetrySeq, setInitRetrySeq] = useState(0);
  const [pickerOpen, setPickerOpen] = useState(false);
  const [pickerQuery, setPickerQuery] = useState("");
  const [saveModalOpen, setSaveModalOpen] = useState(false);
  const [newPresetName, setNewPresetName] = useState("");
  const [selectedBandIdx, setSelectedBandIdx] = useState<number | null>(null);
  const [draggingIdx, setDraggingIdx] = useState<number | null>(null);
  const svgRef = useRef<SVGSVGElement>(null);
  const presetWrapRef = useRef<HTMLDivElement | null>(null);
  const settingsRef = useRef<MicDspSettings | null>(settings);
  settingsRef.current = settings;
  const persistSettingsTimerRef = useRef<number | null>(null);
  const pendingSettingsRef = useRef<MicDspSettings | null>(null);
  const pushSeqRef = useRef(0);
  const lastDragIpcMsRef = useRef(0);

  const [meters, setMeters] = useState<MicMeterSnapshot>({
    running: false,
    input_db: -90,
    output_db: -90,
    noise_floor_db: -70,
    gate_open: false,
    gain_reduction_db: 0,
    deesser_gr_db: 0,
    agc_gain_db: 0,
    lufs_short: -60,
    vad_prob: 0,
    lsnr_db: -15,
    primary_speaker_prob: 0,
    monitoring: false,
    route_status: "Stopped",
    latency_total_ms: 0,
    latency_input_ms: 0,
    latency_dsp_ms: 0,
    latency_algo_ms: 0,
    latency_output_ms: 0,
    latency_health: "stopped",
    underrun_count: 0,
    backlog_trim_count: 0,
    recovering: false,
    recovery_count: 0,
    last_recovery_reason: "",
  });
  const [error, setError] = useState<string | null>(null);
  const [hwMic, setHwMic] = useState<HwMicStatus | null>(null);
  const [repairingCable, setRepairingCable] = useState(false);
  const [cableRepairNote, setCableRepairNote] = useState<{ ok: boolean; msg: string } | null>(null);
  const [micCableDrawerOpen, setMicCableDrawerOpen] = useState(false);
  const [micCableLabelInput, setMicCableLabelInput] = useState("Global Mic");
  const [provisioningMicDriver, setProvisioningMicDriver] = useState(false);
  const [renamingMicCable, setRenamingMicCable] = useState(false);
  const [resyncingAudio, setResyncingAudio] = useState(false);
  const [togglingRun, setTogglingRun] = useState(false);
  const [togglingMonitor, setTogglingMonitor] = useState(false);
  const [recoveryNotice, setRecoveryNotice] = useState<AudioRecoveryEvent | null>(null);
  const recoveryNoticeTimerRef = useRef<number | null>(null);
  const hwMicVolTimerRef = useRef<number | null>(null);
  const pendingHwMicVolRef = useRef<number | null>(null);

  const handleSetHwMicVol = async (pct: number, lock?: boolean) => {
    pendingHwMicVolRef.current = null;
    if (hwMicVolTimerRef.current !== null) {
      clearTimeout(hwMicVolTimerRef.current);
      hwMicVolTimerRef.current = null;
    }
    try {
      const st = await invoke<HwMicStatus>("set_hw_mic_volume", {
        volumePct: pct,
        lockVolume: lock ?? null,
      });
      setHwMic(st);
    } catch (e) {
      setError(String(e));
    }
  };

  const scheduleHwMicVol = (pct: number) => {
    setHwMic((prev) => (prev ? { ...prev, volume_pct: pct, target_pct: pct } : prev));
    pendingHwMicVolRef.current = pct;
    if (hwMicVolTimerRef.current !== null) {
      clearTimeout(hwMicVolTimerRef.current);
    }
    hwMicVolTimerRef.current = window.setTimeout(() => {
      hwMicVolTimerRef.current = null;
      const target = pendingHwMicVolRef.current;
      if (target !== null) {
        void handleSetHwMicVol(target);
      }
    }, 150);
  };

  const flushHwMicVol = () => {
    if (pendingHwMicVolRef.current !== null) {
      void handleSetHwMicVol(pendingHwMicVolRef.current);
    }
  };

  const inDesktopRuntime = isInteractiveRuntime();

  useEffect(() => {
    if (!inDesktopRuntime) return;
    let cancelled = false;
    let loadedProfile: PersistedMicProfile | null = null;
    let loadedDevices: [AudioDeviceInfo[], AudioDeviceInfo[]] | null = null;

    const reconcileDevices = (
      ins: AudioDeviceInfo[],
      outs: AudioDeviceInfo[],
      prof: PersistedMicProfile | null
    ) => {
      const profIn = prof?.selected_input ?? micInitCache?.selectedInput ?? "";
      const profOut = prof?.selected_output ?? micInitCache?.selectedOutput ?? "";

      const defIn =
        profIn && ins.some((d) => d.name === profIn)
          ? profIn
          : ins.find((d) => d.is_default)?.name ?? ins[0]?.name ?? "";
      if (defIn) setSelectedInput(defIn);

      let resolvedOut = profOut || "None (Metering Only)";
      if (profOut === "None (Metering Only)") {
        resolvedOut = "None (Metering Only)";
      } else if (profOut && outs.some((d) => d.name === profOut)) {
        resolvedOut = profOut;
      } else {
        const vb = outs.find((d) => isDedicatedMicCableName(d.name));
        if (vb) resolvedOut = vb.name;
      }
      setSelectedOutput(resolvedOut);

      if (micInitCache) {
        micInitCache = {
          ...micInitCache,
          inputs: ins,
          outputs: outs,
          selectedInput: defIn || micInitCache.selectedInput,
          selectedOutput: resolvedOut,
        };
      }
    };

    // 1. Instant in-memory load so the 11-Stage DSP console renders in <1ms
    Promise.all([
      invoke<SonarMicPreset[]>("get_mic_presets"),
      invoke<PersistedMicProfile>("get_mic_profile"),
    ])
      .then(([pr, prof]) => {
        if (cancelled) return;
        loadedProfile = prof;
        settingsRef.current = prof.settings;
        setError(null);
        setPresets(pr);
        setSettings(prof.settings);
        setAutoStartMic(prof.auto_start_mic);
        if (prof.favorites?.length) setFavorites(prof.favorites);
        if (prof.selected_input) setSelectedInput(prof.selected_input);
        if (prof.selected_output) setSelectedOutput(prof.selected_output);
        micInitCache = {
          presets: pr,
          settings: prof.settings,
          inputs: loadedDevices?.[0] ?? micInitCache?.inputs ?? [],
          outputs: loadedDevices?.[1] ?? micInitCache?.outputs ?? [],
          selectedInput: prof.selected_input || micInitCache?.selectedInput || "",
          selectedOutput:
            prof.selected_output || micInitCache?.selectedOutput || "None (Metering Only)",
          autoStartMic: prof.auto_start_mic,
          favorites: prof.favorites?.length ? prof.favorites : micInitCache?.favorites ?? [],
        };
        if (loadedDevices) {
          reconcileDevices(loadedDevices[0], loadedDevices[1], prof);
        }
      })
      .catch((e) => {
        if (!cancelled) setError(String(e));
      });

    // 2. Non-blocking background Windows WASAPI device scan (never blocks UI mount!)
    invoke<[AudioDeviceInfo[], AudioDeviceInfo[]]>("list_audio_devices")
      .then(([ins, outs]) => {
        if (cancelled) return;
        loadedDevices = [ins, outs];
        setInputs(ins);
        setOutputs(outs);
        reconcileDevices(ins, outs, loadedProfile);
      })
      .catch(() => {
        // Keep UI interactive even if Windows audio enumeration is temporarily busy
      });

    return () => {
      cancelled = true;
    };
  }, [inDesktopRuntime, initRetrySeq]);

  useEffect(() => {
    if (!inDesktopRuntime) return;
    let cancelled = false;
    let hwInFlight = false;
    const pollHw = () => {
      if (hwInFlight || cancelled) return;
      if (typeof document !== "undefined" && document.hidden) return;
      hwInFlight = true;
      invoke<HwMicStatus>("get_hw_mic_status")
        .then((st) => {
          if (!cancelled && pendingHwMicVolRef.current === null) setHwMic(st);
        })
        .catch(() => {})
        .finally(() => {
          hwInFlight = false;
        });
    };
    pollHw();
    const hwId = setInterval(pollHw, 2000);
    return () => {
      cancelled = true;
      clearInterval(hwId);
    };
  }, [inDesktopRuntime]);

  useEffect(() => {
    if (!pickerOpen && !saveModalOpen) return;
    const onDocDown = (e: MouseEvent) => {
      if (presetWrapRef.current && !presetWrapRef.current.contains(e.target as Node)) {
        setPickerOpen(false);
        setSaveModalOpen(false);
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setPickerOpen(false);
        setSaveModalOpen(false);
      }
    };
    document.addEventListener("mousedown", onDocDown);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("mousedown", onDocDown);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [pickerOpen, saveModalOpen]);

  useEffect(() => {
    if (!inDesktopRuntime) return;
    let cancelled = false;
    let metersInFlight = false;
    const unlistenPromise = listen<MicDspSettings>("mic-settings-updated", (ev) => {
      if (cancelled) return;
      if (pendingSettingsRef.current !== null || persistSettingsTimerRef.current !== null) {
        return;
      }
      settingsRef.current = ev.payload;
      setSettings(ev.payload);
      if (micInitCache) {
        micInitCache = { ...micInitCache, settings: ev.payload };
      }
    });
    const unlistenBackupPromise = listen("backup-restored", () => {
      if (cancelled) return;
      if (persistSettingsTimerRef.current !== null) {
        clearTimeout(persistSettingsTimerRef.current);
        persistSettingsTimerRef.current = null;
      }
      pendingSettingsRef.current = null;
      micInitCache = null;
      setInitRetrySeq((n) => n + 1);
    });
    const unlistenDevsPromise = listen("audio-devices-changed", () => {
      if (cancelled) return;
      invoke<[AudioDeviceInfo[], AudioDeviceInfo[]]>("list_audio_devices")
        .then(([ins, outs]) => {
          if (!cancelled) {
            setInputs(ins);
            setOutputs(outs);
          }
        })
        .catch(() => {});
    });
    const unlistenRecPromise = listen<AudioRecoveryEvent>("audio-recovery-event", (ev) => {
      if (cancelled) return;
      setRecoveryNotice(ev.payload);
      if (recoveryNoticeTimerRef.current !== null) {
        clearTimeout(recoveryNoticeTimerRef.current);
        recoveryNoticeTimerRef.current = null;
      }
      if (ev.payload.kind === "recovered") {
        recoveryNoticeTimerRef.current = window.setTimeout(() => {
          recoveryNoticeTimerRef.current = null;
          setRecoveryNotice(null);
        }, 7000);
      }
    });
    const id = setInterval(() => {
      if (metersInFlight || cancelled) return;
      if (typeof document !== "undefined" && document.hidden) return;
      metersInFlight = true;
      invoke<MicMeterSnapshot>("get_mic_meters")
        .then((snap) => {
          if (!cancelled) setMeters(snap);
        })
        .catch(() => {})
        .finally(() => {
          metersInFlight = false;
        });
    }, 65);
    return () => {
      cancelled = true;
      clearInterval(id);
      if (recoveryNoticeTimerRef.current !== null) {
        clearTimeout(recoveryNoticeTimerRef.current);
        recoveryNoticeTimerRef.current = null;
      }
      unlistenPromise.then((fn) => fn()).catch(() => {});
      unlistenBackupPromise.then((fn) => fn()).catch(() => {});
      unlistenDevsPromise.then((fn) => fn()).catch(() => {});
      unlistenRecPromise.then((fn) => fn()).catch(() => {});
    };
  }, [inDesktopRuntime]);

  const handleResyncAudio = async () => {
    if (resyncingAudio) return;
    setResyncingAudio(true);
    setError(null);
    try {
      await invoke<string>("resync_audio_engines");
    } catch (e) {
      setError(String(e));
    } finally {
      setResyncingAudio(false);
    }
  };

  const handleResetLatencyStats = () => {
    invoke("reset_mic_latency_stats").catch(() => {});
  };

  const persistPrefs = (
    nextIn: string,
    nextOut: string,
    nextAuto: boolean,
    nextFavs: string[]
  ) => {
    invoke("save_mic_profile_prefs", {
      selectedInput: nextIn,
      selectedOutput: nextOut,
      autoStartMic: nextAuto,
      favorites: nextFavs,
    }).catch(() => {});
  };

  useEffect(() => {
    return () => {
      if (persistSettingsTimerRef.current !== null) {
        clearTimeout(persistSettingsTimerRef.current);
        persistSettingsTimerRef.current = null;
      }
      const pending = pendingSettingsRef.current;
      if (pending) {
        pendingSettingsRef.current = null;
        invoke("update_mic_settings", { settings: pending, persist: true }).catch(() => {});
      }
      if (hwMicVolTimerRef.current !== null) {
        clearTimeout(hwMicVolTimerRef.current);
        hwMicVolTimerRef.current = null;
      }
      const pendingHw = pendingHwMicVolRef.current;
      if (pendingHw !== null) {
        pendingHwMicVolRef.current = null;
        invoke("set_hw_mic_volume", { volumePct: pendingHw, lockVolume: null }).catch(() => {});
      }
    };
  }, []);

  const pushSettings = async (next: MicDspSettings, persist = true) => {
    const seq = ++pushSeqRef.current;
    const prev = settingsRef.current;
    settingsRef.current = next;
    setSettings(next);
    if (micInitCache) {
      micInitCache = { ...micInitCache, settings: next };
    }
    if (persist) {
      if (persistSettingsTimerRef.current !== null) {
        clearTimeout(persistSettingsTimerRef.current);
        persistSettingsTimerRef.current = null;
      }
      pendingSettingsRef.current = null;
    } else {
      pendingSettingsRef.current = next;
      if (persistSettingsTimerRef.current !== null) {
        clearTimeout(persistSettingsTimerRef.current);
      }
      persistSettingsTimerRef.current = window.setTimeout(() => {
        persistSettingsTimerRef.current = null;
        const latest = pendingSettingsRef.current;
        if (!latest) return;
        pendingSettingsRef.current = null;
        invoke("update_mic_settings", { settings: latest, persist: true }).catch(() => {});
      }, 250);
    }
    try {
      await invoke("update_mic_settings", { settings: next, persist });
    } catch (e) {
      if (pushSeqRef.current === seq && prev) {
        settingsRef.current = prev;
        setSettings(prev);
        if (micInitCache) {
          micInitCache = { ...micInitCache, settings: prev };
        }
      }
      setError(String(e));
    }
  };

  const handleApplyPreset = async (presetId: string) => {
    pushSeqRef.current += 1;
    if (persistSettingsTimerRef.current !== null) {
      clearTimeout(persistSettingsTimerRef.current);
      persistSettingsTimerRef.current = null;
    }
    pendingSettingsRef.current = null;
    try {
      const updated = await invoke<MicDspSettings | null>("apply_mic_preset", { presetId });
      if (updated) {
        settingsRef.current = updated;
        setSettings(updated);
        if (micInitCache) {
          micInitCache = { ...micInitCache, settings: updated };
        }
        setPickerOpen(false);
      }
    } catch (e) {
      setError(String(e));
    }
  };

  const handleSaveCustomPreset = async () => {
    const trimmed = newPresetName.trim();
    if (!trimmed) return;
    try {
      const all = await invoke<SonarMicPreset[]>("save_custom_mic_preset", { name: trimmed });
      setPresets(all);
      const created = all[all.length - 1];
      const currentSettings = settingsRef.current ?? settings;
      if (created && currentSettings) {
        const nextSettings: MicDspSettings = { ...currentSettings, active_preset_id: created.id };
        settingsRef.current = nextSettings;
        setSettings(nextSettings);
        if (micInitCache) {
          micInitCache = { ...micInitCache, presets: all, settings: nextSettings };
        }
      } else if (micInitCache) {
        micInitCache = { ...micInitCache, presets: all };
      }
      setNewPresetName("");
      setSaveModalOpen(false);
    } catch (e) {
      setError(String(e));
    }
  };

  const dedicatedMicCable = useMemo(
    () => outputs.find((d) => isDedicatedMicCableName(d.name)) ?? null,
    [outputs]
  );

  const isVirtualCableSelected =
    selectedOutput !== "None (Metering Only)" &&
    /(hi-fi|hifi|stream audio|streamer kit|stream mix|vb-audio|cable|virtual)/i.test(
      selectedOutput
    );

  const micUsingStreamCable =
    selectedOutput !== "None (Metering Only)" && isStreamAudioCableName(selectedOutput);

  const handleRescanMicDevices = async () => {
    try {
      const [ins, outs] = await invoke<[AudioDeviceInfo[], AudioDeviceInfo[]]>("list_audio_devices");
      setInputs(ins);
      setOutputs(outs);
      if (micInitCache) {
        micInitCache = { ...micInitCache, inputs: ins, outputs: outs };
      }
    } catch (e) {
      setCableRepairNote({ ok: false, msg: String(e) });
    }
  };

  const handleInstallMicDriver = async () => {
    if (provisioningMicDriver) return;
    setProvisioningMicDriver(true);
    setCableRepairNote(null);
    setError(null);
    const label = micCableLabelInput.trim() || "Global Mic";
    const wasRunning = meters.running;
    try {
      const [ins, outs] = await invoke<[AudioDeviceInfo[], AudioDeviceInfo[]]>(
        "install_bundled_mic_driver",
        { customName: label }
      );
      setInputs(ins);
      setOutputs(outs);
      const installedCable = outs.find((d) => isDedicatedMicCableName(d.name));
      let nextOut = selectedOutput;
      if (installedCable) {
        nextOut = installedCable.name;
        setSelectedOutput(nextOut);
        persistPrefs(selectedInput, nextOut, autoStartMic, favorites);
        if (wasRunning) {
          await invoke("start_mic_engine", {
            inputDevice: selectedInput || null,
            outputDevice: nextOut,
          });
        }
      }
      if (micInitCache) {
        micInitCache = {
          ...micInitCache,
          inputs: ins,
          outputs: outs,
          selectedOutput: nextOut,
        };
      }
      setCableRepairNote({
        ok: true,
        msg: installedCable
          ? `Global Mic cable ready: "${installedCable.name}" (48 kHz synced). Pick it as your Microphone in Discord, OBS, Meld Studio, or games.`
          : `Global Mic driver provisioned as "${label} (Streamer Kit Mic)". Click Rescan (or reboot once if Windows deferred driver start).`,
      });
    } catch (e) {
      setCableRepairNote({ ok: false, msg: String(e) });
    } finally {
      setProvisioningMicDriver(false);
    }
  };

  const handleRenameMicCable = async () => {
    if (renamingMicCable) return;
    const targetCable = isDedicatedMicCableName(selectedOutput)
      ? selectedOutput
      : dedicatedMicCable?.name ?? "";
    if (!targetCable) {
      setCableRepairNote({
        ok: false,
        msg: "Install the bundled Global Mic virtual cable first before renaming it.",
      });
      return;
    }
    const nextLabel = micCableLabelInput.trim() || "Global Mic";
    setRenamingMicCable(true);
    setCableRepairNote(null);
    setError(null);
    const wasRunningOnTarget =
      meters.running && selectedOutput.toLowerCase() === targetCable.toLowerCase();
    try {
      if (wasRunningOnTarget) {
        await invoke("stop_mic_engine");
      }
      const msg = await invoke<string>("rename_mic_cable_windows", {
        selectedDeviceName: targetCable,
        newCustomName: nextLabel,
      });
      const [ins, outs] = await invoke<[AudioDeviceInfo[], AudioDeviceInfo[]]>("list_audio_devices");
      setInputs(ins);
      setOutputs(outs);
      const renamedCable =
        outs.find(
          (d) =>
            isDedicatedMicCableName(d.name) &&
            d.name.toLowerCase().includes(nextLabel.toLowerCase())
        ) ?? outs.find((d) => isDedicatedMicCableName(d.name));
      let nextOut = selectedOutput;
      if (renamedCable) {
        nextOut = renamedCable.name;
        setSelectedOutput(nextOut);
        persistPrefs(selectedInput, nextOut, autoStartMic, favorites);
      }
      if (wasRunningOnTarget && renamedCable) {
        await invoke("start_mic_engine", {
          inputDevice: selectedInput || null,
          outputDevice: renamedCable.name,
        });
      }
      if (micInitCache) {
        micInitCache = {
          ...micInitCache,
          inputs: ins,
          outputs: outs,
          selectedOutput: nextOut,
        };
      }
      setCableRepairNote({ ok: true, msg });
    } catch (e) {
      setCableRepairNote({ ok: false, msg: String(e) });
    } finally {
      setRenamingMicCable(false);
    }
  };

  const handleRepairCableSync = async () => {
    const targetCable = isVirtualCableSelected
      ? selectedOutput
      : dedicatedMicCable?.name ?? "";
    if (!targetCable || repairingCable) return;
    setRepairingCable(true);
    setCableRepairNote(null);
    setError(null);
    const wasRunning = meters.running;
    try {
      if (wasRunning) {
        await invoke("stop_mic_engine");
      }
      const msg = await invoke<string>("repair_virtual_cable_audio", {
        deviceName: targetCable,
      });
      if (wasRunning) {
        await invoke("start_mic_engine", {
          inputDevice: selectedInput || null,
          outputDevice: selectedOutput === "None (Metering Only)" ? null : selectedOutput,
        });
      }
      setCableRepairNote({
        ok: true,
        msg: wasRunning ? `${msg} Mic engine restarted cleanly.` : msg,
      });
    } catch (e) {
      setCableRepairNote({ ok: false, msg: String(e) });
    } finally {
      setRepairingCable(false);
    }
  };

  const handleToggleRun = async () => {
    if (togglingRun) return;
    setTogglingRun(true);
    setError(null);
    try {
      if (meters.running) {
        await invoke("stop_mic_engine");
      } else {
        persistPrefs(selectedInput, selectedOutput, autoStartMic, favorites);
        await invoke("start_mic_engine", {
          inputDevice: selectedInput || null,
          outputDevice: selectedOutput === "None (Metering Only)" ? null : selectedOutput,
        });
        invoke<[AudioDeviceInfo[], AudioDeviceInfo[]]>("list_audio_devices")
          .then(([ins, outs]) => {
            setInputs(ins);
            setOutputs(outs);
          })
          .catch(() => {});
      }
    } catch (e) {
      setError(String(e));
    } finally {
      setTogglingRun(false);
    }
  };

  const handleToggleMonitor = async () => {
    if (togglingMonitor) return;
    setTogglingMonitor(true);
    setError(null);
    try {
      if (!meters.running && !meters.monitoring) {
        // When the mic filter is OFF and the user clicks "Hear Myself", start in Raw (bypassed)
        // mode so they hear their unfiltered mic first and can A/B compare against the AI filter.
        const currentSettings = settingsRef.current ?? settings;
        if (currentSettings && !currentSettings.bypass) {
          pushSeqRef.current += 1;
          if (persistSettingsTimerRef.current !== null) {
            clearTimeout(persistSettingsTimerRef.current);
            persistSettingsTimerRef.current = null;
          }
          pendingSettingsRef.current = null;
          const rawSettings: MicDspSettings = { ...currentSettings, bypass: true };
          settingsRef.current = rawSettings;
          setSettings(rawSettings);
          if (micInitCache) {
            micInitCache = { ...micInitCache, settings: rawSettings };
          }
          await invoke("update_mic_settings", { settings: rawSettings, persist: false });
        }
        await invoke("start_mic_engine", {
          inputDevice: selectedInput || null,
          outputDevice: selectedOutput === "None (Metering Only)" ? null : selectedOutput,
        });
      }
      await invoke("toggle_mic_monitor");
    } catch (e) {
      setError(String(e));
    } finally {
      setTogglingMonitor(false);
    }
  };

  const activePreset = useMemo(
    () => presets.find((p) => p.id === settings?.active_preset_id),
    [presets, settings?.active_preset_id]
  );

  const toggleFavorite = (name: string) => {
    const next = favorites.includes(name)
      ? favorites.filter((n) => n !== name)
      : favorites.length >= 9
      ? favorites
      : [...favorites, name];
    setFavorites(next);
    persistPrefs(selectedInput, selectedOutput, autoStartMic, next);
    if (micInitCache) {
      micInitCache = { ...micInitCache, favorites: next };
    }
  };

  const W = 1000;
  const H = 225;
  const curvePath = useMemo(() => {
    if (!settings) return "";
    const pts: string[] = [];
    const steps = 180;
    for (let i = 0; i <= steps; i++) {
      const x = (i / steps) * W;
      const f = xToFreq(x, W);
      let totalDb = 0;
      if (settings.parametric_eq_enabled) {
        for (const band of settings.filters) {
          totalDb += biquadMagDb(band, f);
        }
      }
      const y = dbToY(totalDb, H);
      pts.push(`${i === 0 ? "M" : "L"}${x.toFixed(1)},${y.toFixed(1)}`);
    }
    return pts.join(" ");
  }, [settings]);

  const handleSvgPointerMove = (e: React.PointerEvent<SVGSVGElement>) => {
    const curr = settingsRef.current;
    if (draggingIdx === null || !curr || !svgRef.current) return;
    const rect = svgRef.current.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;
    const x = ((e.clientX - rect.left) / rect.width) * W;
    const y = ((e.clientY - rect.top) / rect.height) * H;
    const nextFreq = Math.round(xToFreq(x, W));
    const nextGain = Math.round(yToDb(y, H) * 2) / 2;
    const nextFilters = [...curr.filters];
    const band = nextFilters[draggingIdx];
    if (!band) return;
    const locked =
      band.filter_type === "highPass" ||
      band.filter_type === "highPassFilter" ||
      band.filter_type === "lowPass" ||
      band.filter_type === "lowPassFilter" ||
      band.filter_type === "bandPass";
    nextFilters[draggingIdx] = {
      ...band,
      enabled: true,
      frequency: nextFreq,
      gain: locked ? 0 : nextGain,
    };
    const next: MicDspSettings = { ...curr, filters: nextFilters };
    const now = Date.now();
    if (now - lastDragIpcMsRef.current >= 32) {
      lastDragIpcMsRef.current = now;
      void pushSettings(next, false);
    } else {
      settingsRef.current = next;
      setSettings(next);
      pendingSettingsRef.current = next;
      if (micInitCache) {
        micInitCache = { ...micInitCache, settings: next };
      }
    }
  };

  const finishEqDrag = () => {
    if (draggingIdx === null) return;
    setDraggingIdx(null);
    const latest = settingsRef.current;
    if (latest) {
      void pushSettings(latest, true);
    }
  };

  const waveAmp = meters.running
    ? Math.max(0.15, Math.min(1, (meters.output_db + 65) / 55))
    : 0.35;
  const wavePath = useMemo(() => {
    const pts: string[] = [];
    for (let x = 0; x <= 200; x += 2) {
      const norm = x / 200;
      const env = Math.sin(norm * Math.PI);
      const y = 26 + Math.sin(x * 0.28) * 22 * env * env * waveAmp;
      pts.push(`${x === 0 ? "M" : "L"}${x},${y.toFixed(1)}`);
    }
    return pts.join(" ");
  }, [waveAmp]);

  if (!inDesktopRuntime) {
    return (
      <div className="bg-[#1d2027] border border-white/10 rounded-xl p-6 space-y-2 text-zinc-200">
        <div className="flex items-center gap-2 text-sm font-bold">
          <Mic className="w-4 h-4 text-[#5b6ef5]" />
          AI Mic Filter — Desktop Runtime Required
        </div>
        <p className="text-xs text-zinc-400">
          Launch Streamer Kit on Windows via <span className="font-mono text-zinc-200">npm run tauri dev</span> or the built Windows installer to load live WASAPI microphones, DeepFilterNet3 DSP, and 48 kHz virtual cable sync.
        </p>
      </div>
    );
  }

  if (!settings) {
    return (
      <div className="p-8 space-y-3 text-zinc-400">
        <div>Loading 11-Stage Broadcast Mic DSP...</div>
        {error && (
          <div className="rounded-lg border border-rose-500/35 bg-rose-500/10 p-3 text-xs text-rose-200 flex items-center justify-between gap-3">
            <span>{error}</span>
            <button
              type="button"
              onClick={() => {
                setError(null);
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

  const aiOn = settings.ai_noise_canceling.enabled;
  const bc = settings.broadcast;
  const selectedBand = selectedBandIdx !== null ? settings.filters[selectedBandIdx] : null;

  return (
    <div className="space-y-4 text-zinc-100">
      {/* 1-Time Bundled Global Mic Virtual Cable Setup Banner (Windows only — Linux auto-provisions PipeWire virtual mic) */}
      {!IS_LINUX && outputs.length > 0 && !dedicatedMicCable && (
        <div className="bg-indigo-500/15 border border-indigo-400/35 rounded-xl px-4 py-3 flex flex-col gap-2 text-xs">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div>
              <span className="font-bold text-indigo-200">
                1-Time Global Mic Cable Setup:
              </span>{" "}
              <span className="text-zinc-300">
                Install the bundled{" "}
                <strong className="text-white">Global Mic (Streamer Kit Mic)</strong> virtual cable
                so your AI-filtered voice routes cleanly into Discord, OBS, Meld Studio &amp; games
                without colliding with <strong>Stream Audio (Streamer Kit)</strong>.
              </span>
            </div>
            <button
              type="button"
              disabled={provisioningMicDriver}
              onClick={handleInstallMicDriver}
              className="px-3.5 py-1.5 rounded-lg bg-[#5b6ef5] hover:bg-[#4b5ee6] disabled:opacity-60 disabled:cursor-wait font-bold text-white whitespace-nowrap"
            >
              {provisioningMicDriver
                ? "Installing Global Mic Cable..."
                : "Install Global Mic Cable"}
            </button>
          </div>
        </div>
      )}

      {/* Guard if user accidentally selected the Audio Router's Stream Audio cable for AI Mic */}
      {micUsingStreamCable && (
        <div className="rounded-xl border border-amber-500/40 bg-amber-500/10 px-4 py-2.5 flex flex-wrap items-center justify-between gap-3 text-xs text-amber-200">
          <div>
            <strong className="text-amber-100">{selectedOutput}</strong> is reserved for your{" "}
            <strong>Stream Audio Router</strong> mix. Use a separate{" "}
            <strong>Global Mic (Streamer Kit Mic)</strong> cable so your mic and stream audio stay
            independently controllable.
          </div>
          {dedicatedMicCable ? (
            <button
              type="button"
              onClick={() => {
                const nextOut = dedicatedMicCable.name;
                setSelectedOutput(nextOut);
                persistPrefs(selectedInput, nextOut, autoStartMic, favorites);
                if (meters.running) {
                  setError(null);
                  invoke("start_mic_engine", {
                    inputDevice: selectedInput || null,
                    outputDevice: nextOut,
                  }).catch((err) => setError(String(err)));
                }
              }}
              className="px-3 py-1 rounded-md bg-amber-500/25 hover:bg-amber-500/35 border border-amber-400/45 font-bold text-amber-100 whitespace-nowrap"
            >
              Switch to {dedicatedMicCable.name}
            </button>
          ) : (
            <button
              type="button"
              disabled={provisioningMicDriver}
              onClick={handleInstallMicDriver}
              className="px-3 py-1 rounded-md bg-amber-500/25 hover:bg-amber-500/35 border border-amber-400/45 font-bold text-amber-100 whitespace-nowrap disabled:opacity-60"
            >
              {provisioningMicDriver ? "Installing..." : "Install Global Mic Cable"}
            </button>
          )}
        </div>
      )}

      {/* Compact Device, Auto-Start & Engine Bar */}
      <div className="flex flex-wrap items-center justify-between gap-3 bg-[#1d2027] border border-white/10 rounded-xl px-4 py-2.5">
        <div className="flex flex-wrap items-center gap-2">
          <div className="flex items-center gap-1.5 text-xs font-semibold text-zinc-300 mr-1">
            <Mic className="w-3.5 h-3.5 text-[#5b6ef5]" />
            <span>MIC ROUTING</span>
          </div>
          <select
            value={selectedInput}
            onChange={(e) => {
              const nextIn = e.target.value;
              setSelectedInput(nextIn);
              persistPrefs(nextIn, selectedOutput, autoStartMic, favorites);
              if (meters.running) {
                setError(null);
                invoke("start_mic_engine", {
                  inputDevice: nextIn || null,
                  outputDevice: selectedOutput === "None (Metering Only)" ? null : selectedOutput,
                }).catch((err) => setError(String(err)));
              }
            }}
            className="bg-[#14171d] border border-white/10 rounded-md px-2.5 py-1.5 text-xs text-zinc-200 max-w-[200px]"
          >
            {selectedInput && !inputs.some((d) => d.name === selectedInput) && (
              <option value={selectedInput}>In: {selectedInput} (Disconnected)</option>
            )}
            {inputs.map((d) => (
              <option key={d.name} value={d.name}>
                In: {d.name}
              </option>
            ))}
          </select>
          <select
            value={selectedOutput}
            onChange={(e) => {
              const nextOut = e.target.value;
              setSelectedOutput(nextOut);
              persistPrefs(selectedInput, nextOut, autoStartMic, favorites);
              if (meters.running) {
                setError(null);
                invoke("start_mic_engine", {
                  inputDevice: selectedInput || null,
                  outputDevice: nextOut === "None (Metering Only)" ? null : nextOut,
                }).catch((err) => setError(String(err)));
              }
            }}
            className="bg-[#14171d] border border-white/10 rounded-md px-2.5 py-1.5 text-xs text-zinc-200 max-w-[230px]"
          >
            <option value="None (Metering Only)">Out: Metering Only</option>
            {selectedOutput &&
              selectedOutput !== "None (Metering Only)" &&
              !outputs.some((d) => d.name === selectedOutput) && (
                <option value={selectedOutput}>Out: {selectedOutput} (Disconnected)</option>
              )}
            {outputs.map((d) => {
              const isMicCable = isDedicatedMicCableName(d.name);
              const isStreamCable = isStreamAudioCableName(d.name);
              const label = isMicCable
                ? `🟢 Out: ${d.name}`
                : isStreamCable
                ? `Out: ${d.name} — [Stream Router]`
                : `Out: ${d.name}`;
              return (
                <option key={d.name} value={d.name}>
                  {label}
                </option>
              );
            })}
          </select>

          <button
            type="button"
            onClick={() => setMicCableDrawerOpen((v) => !v)}
            className={`flex items-center gap-1.5 px-2.5 py-1.5 rounded-md text-[11px] font-semibold border transition ${
              micCableDrawerOpen
                ? "bg-[#5b6ef5] border-[#5b6ef5] text-white"
                : "bg-[#14171d] hover:bg-[#232836] border-white/10 text-zinc-200"
            }`}
            title="Install, sync 48 kHz, or custom-rename your Global Mic virtual cable"
          >
            <Tag className="w-3 h-3" />
            Mic Cable Setup
          </button>

          {isVirtualCableSelected && (
            <button
              type="button"
              disabled={repairingCable}
              onClick={handleRepairCableSync}
              className="flex items-center gap-1 px-2.5 py-1.5 rounded-md bg-cyan-500/15 hover:bg-cyan-500/25 border border-cyan-400/35 text-[11px] font-semibold text-cyan-200 transition disabled:opacity-50"
              title="Lock both Playback and Recording sides of this virtual cable to identical 48 kHz stereo and disable Enhancements/Exclusive Mode to eliminate rhythmic tapping or clicks"
            >
              <Wrench className="w-3 h-3" />
              {repairingCable ? "Syncing 48kHz..." : "Fix 48kHz Sync"}
            </button>
          )}

          <label className="flex items-center gap-1.5 text-[11px] text-zinc-300 ml-1 cursor-pointer">
            <input
              type="checkbox"
              checked={autoStartMic}
              onChange={(e) => {
                setAutoStartMic(e.target.checked);
                persistPrefs(selectedInput, selectedOutput, e.target.checked, favorites);
              }}
              className="accent-[#5b6ef5] rounded"
            />
            Auto-Start
          </label>
        </div>

        <div className="flex items-center gap-2">
          <span
            className={`text-[11px] font-mono px-2.5 py-1 rounded-md border ${
              meters.running
                ? "bg-emerald-500/10 border-emerald-500/30 text-emerald-300"
                : "bg-zinc-800 border-white/10 text-zinc-400"
            }`}
          >
            {meters.running
              ? `IN ${meters.input_db.toFixed(0)} → OUT ${meters.output_db.toFixed(0)} dB • ${meters.lufs_short.toFixed(1)} LUFS`
              : "Stopped"}
          </span>

          <button
            onClick={() => pushSettings({ ...settings, bypass: !settings.bypass })}
            className={`px-2.5 py-1.5 rounded-md text-xs font-semibold border ${
              settings.bypass
                ? "bg-amber-500/20 border-amber-500/40 text-amber-300"
                : "bg-[#282c34] border-white/10 text-zinc-300"
            }`}
          >
            {settings.bypass ? "Bypassed" : "DSP On"}
          </button>

          <button
            onClick={handleToggleRun}
            disabled={togglingRun}
            className={`flex items-center gap-1.5 px-3.5 py-1.5 rounded-md text-xs font-bold disabled:opacity-60 disabled:cursor-wait ${
              meters.running
                ? "bg-rose-600 hover:bg-rose-500 text-white"
                : "bg-[#5b6ef5] hover:bg-[#4e60e6] text-white"
            }`}
          >
            {meters.running ? <Square className="w-3 h-3" /> : <Play className="w-3 h-3" />}
            {meters.running ? "Stop" : "Start Mic"}
          </button>
        </div>
      </div>

      {/* GLOBAL MIC CABLE SETUP & CUSTOM RENAMER DRAWER */}
      {micCableDrawerOpen && (
        <div className="bg-[#181b22] border border-indigo-500/30 rounded-xl p-4 space-y-3 text-xs shadow-xl">
          <div className="flex items-center justify-between border-b border-white/[0.07] pb-2">
            <div className="flex items-center gap-2">
              <Cable className="w-4 h-4 text-[#5b6ef5]" />
              <span className="font-bold text-white">
                Global Mic Virtual Cable — Setup &amp; Custom Name
              </span>
              <span
                className={`px-2 py-0.5 rounded-md text-[10px] font-semibold border ${
                  dedicatedMicCable
                    ? "bg-emerald-500/15 border-emerald-500/35 text-emerald-300"
                    : "bg-amber-500/15 border-amber-500/35 text-amber-300"
                }`}
              >
                {dedicatedMicCable ? `Ready: ${dedicatedMicCable.name}` : "Not Installed Yet"}
              </span>
            </div>
            <button
              type="button"
              onClick={() => setMicCableDrawerOpen(false)}
              className="text-zinc-400 hover:text-white p-1"
            >
              <X className="w-4 h-4" />
            </button>
          </div>

          <div className={IS_LINUX ? "grid grid-cols-1 gap-3.5" : "grid grid-cols-1 md:grid-cols-2 gap-3.5"}>
            <div className="bg-[#11141a] border border-white/[0.07] rounded-xl p-3.5 space-y-2.5">
              <div className="font-bold text-emerald-300">
                {IS_LINUX
                  ? "Linux PipeWire Virtual Mic — StreamerKit-Mic"
                  : '1. Bundled Global Mic Driver — "Global Mic (Streamer Kit Mic)"'}
              </div>
              <p className="text-[11px] text-zinc-400 leading-relaxed">
                {IS_LINUX ? (
                  <>
                    Automatically created in PipeWire/PulseAudio at 48 kHz (no driver install
                    needed). Select{" "}
                    <strong className="text-zinc-200">StreamerKit-Mic</strong> as your input in{" "}
                    <strong className="text-zinc-200">Discord, OBS &amp; games</strong>.
                  </>
                ) : (
                  <>
                    Dedicated exclusively for your AI-filtered voice in{" "}
                    <strong className="text-zinc-200">Discord, OBS, Meld Studio &amp; games</strong>.
                    Runs independently alongside{" "}
                    <strong className="text-zinc-200">Stream Audio (Streamer Kit)</strong> (used in
                    Audio Router) and keeps your default headset &amp; physical mic untouched.
                  </>
                )}
              </p>
              <div className="flex flex-wrap items-center gap-2 pt-0.5">
                {!IS_LINUX && (
                  <>
                    <button
                      type="button"
                      disabled={provisioningMicDriver}
                      onClick={handleInstallMicDriver}
                      className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-emerald-600 hover:bg-emerald-500 disabled:opacity-60 font-bold text-white"
                    >
                      <ExternalLink className="w-3.5 h-3.5" />
                      {provisioningMicDriver
                        ? "Provisioning..."
                        : dedicatedMicCable
                        ? "Re-Verify Driver & Name"
                        : "Install Global Mic Driver"}
                    </button>
                    <button
                      type="button"
                      disabled={repairingCable || (!isVirtualCableSelected && !dedicatedMicCable)}
                      onClick={handleRepairCableSync}
                      className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-cyan-500/15 hover:bg-cyan-500/25 border border-cyan-400/35 font-semibold text-cyan-200 disabled:opacity-50"
                    >
                      <Wrench className="w-3.5 h-3.5 text-cyan-300" />
                      {repairingCable ? "Syncing..." : "Fix 48kHz Sync"}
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
                  onClick={handleRescanMicDevices}
                  className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-[#1a2030] hover:bg-[#232b40] border border-white/10 font-semibold text-zinc-200"
                >
                  <RefreshCw className="w-3.5 h-3.5 text-indigo-400" />
                  Rescan
                </button>
              </div>
            </div>

            {!IS_LINUX && (
            <div className="bg-[#11141a] border border-white/[0.07] rounded-xl p-3.5 space-y-2.5">
              <div className="font-bold text-cyan-300">
                2. Custom Name in Windows (Discord / OBS / Games)
              </div>
              <p className="text-[11px] text-zinc-400 leading-relaxed">
                Name your Global Mic virtual cable anything you like so it stands out cleanly under{" "}
                <strong className="text-zinc-200">Input / Microphone</strong> in every app:
              </p>
              <div className="flex items-center gap-1.5 flex-wrap">
                {["Global Mic", "AI Mic", "Studio Mic"].map((preset) => (
                  <button
                    key={preset}
                    type="button"
                    onClick={() => setMicCableLabelInput(preset)}
                    className={`px-2 py-0.5 rounded text-[10px] font-semibold border ${
                      micCableLabelInput === preset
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
                  value={micCableLabelInput}
                  onChange={(e) => setMicCableLabelInput(e.target.value)}
                  placeholder="e.g. Global Mic"
                  className="flex-1 bg-[#151a25] border border-white/10 rounded-lg px-2.5 py-1.5 text-xs font-semibold text-white"
                />
                <button
                  type="button"
                  disabled={renamingMicCable || !dedicatedMicCable}
                  onClick={handleRenameMicCable}
                  className="px-3 py-1.5 rounded-lg bg-[#5b6ef5] hover:bg-[#4b5ee6] font-bold text-white whitespace-nowrap disabled:opacity-50"
                >
                  {renamingMicCable ? "Renaming..." : "Rename Mic Cable"}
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
            </div>
            )}
          </div>
        </div>
      )}

      {/* PHYSICAL PNP MIC WINDOWS SYSTEM VOLUME GUARD (80% SWEET SPOT) */}
      <div className="bg-[#1b1f28] border border-emerald-500/20 rounded-xl px-4 py-2.5 flex flex-wrap items-center justify-between gap-3">
        <div className="flex items-center gap-2 min-w-0">
          <Lock className="w-3.5 h-3.5 text-emerald-400 flex-shrink-0" />
          <span className="text-xs text-zinc-400">System PnP Mic Volume:</span>
          <span className="text-xs font-semibold text-zinc-100 truncate">
            {hwMic?.device_name ?? "Physical USB Mic"}
          </span>
          {hwMic?.is_windows_default && (
            <span className="px-1.5 py-0.5 rounded bg-emerald-500/15 border border-emerald-500/30 text-[10px] font-semibold text-emerald-300">
              Default Mic
            </span>
          )}
        </div>

        <div className="flex items-center gap-3 flex-wrap">
          <input
            type="range"
            min={10}
            max={100}
            step={1}
            value={hwMic?.volume_pct ?? 80}
            onChange={(e) => scheduleHwMicVol(parseInt(e.target.value, 10))}
            onPointerUp={flushHwMicVol}
            onKeyUp={flushHwMicVol}
            className="w-28 accent-emerald-400"
          />
          <span
            className={`text-xs font-mono font-bold w-10 text-right ${
              (hwMic?.volume_pct ?? 80) === 80 ? "text-emerald-400" : "text-amber-300"
            }`}
          >
            {hwMic?.volume_pct ?? 80}%
          </span>

          <button
            onClick={() => handleSetHwMicVol(80, true)}
            className="px-2.5 py-1 rounded-md bg-emerald-600 hover:bg-emerald-500 text-[11px] font-bold text-white"
            title={
              IS_LINUX
                ? "Set system hardware mic volume to 80% and keep it locked (never touches virtual sinks)"
                : "Set Windows hardware mic volume to 80% and keep it locked (never touches CABLE Output)"
            }
          >
            80% Sweet Spot
          </button>

          <label className="flex items-center gap-1.5 text-[11px] text-zinc-300 cursor-pointer">
            <input
              type="checkbox"
              checked={hwMic?.locked ?? true}
              onChange={(e) =>
                handleSetHwMicVol(hwMic?.target_pct ?? 80, e.target.checked)
              }
              className="rounded accent-emerald-500"
            />
            Lock {hwMic?.target_pct ?? 80}%
          </label>
        </div>
      </div>

      {/* LIVE LATENCY & AUTO-RECOVERY MONITOR */}
      {(() => {
        const health = meters.recovering
          ? "recovering"
          : meters.latency_health ?? (meters.running ? "healthy" : "stopped");
        const totalMs = meters.latency_total_ms ?? 0;
        const inMs = meters.latency_input_ms ?? 0;
        const dspMs = meters.latency_dsp_ms ?? 0;
        const algoMs = meters.latency_algo_ms ?? 0;
        const outMs = meters.latency_output_ms ?? 0;
        const underruns = meters.underrun_count ?? 0;
        const trims = meters.backlog_trim_count ?? 0;
        const recoveries = meters.recovery_count ?? 0;
        const dspPct = Math.min(100, Math.max(0, (dspMs / 10) * 100));

        const badgeClass =
          health === "recovering"
            ? "bg-cyan-500/15 border-cyan-400/40 text-cyan-200 animate-pulse"
            : health === "critical"
            ? "bg-rose-500/15 border-rose-500/40 text-rose-300"
            : health === "warn"
            ? "bg-amber-500/15 border-amber-500/40 text-amber-200"
            : health === "healthy"
            ? "bg-emerald-500/15 border-emerald-500/35 text-emerald-300"
            : "bg-zinc-800 border-white/10 text-zinc-400";

        const healthLabel =
          health === "recovering"
            ? "Auto-Recovering"
            : health === "critical"
            ? "High Drift"
            : health === "warn"
            ? "Elevated"
            : health === "healthy"
            ? "Healthy"
            : "Idle";

        const dspColor =
          dspMs >= 8.5
            ? "text-rose-300"
            : dspMs >= 6.0
            ? "text-amber-300"
            : "text-emerald-300";

        const dspBarColor =
          dspMs >= 8.5 ? "bg-rose-500" : dspMs >= 6.0 ? "bg-amber-400" : "bg-emerald-400";

        return (
          <div className="bg-[#181c24] border border-white/10 rounded-xl px-4 py-2.5 flex flex-wrap items-center justify-between gap-3">
            <div className="flex flex-wrap items-center gap-3">
              <div className="flex items-center gap-1.5">
                <Activity className="w-3.5 h-3.5 text-cyan-400" />
                <span className="text-[11px] font-bold tracking-wider uppercase text-zinc-300">
                  Live Latency
                </span>
                <span className={`px-2 py-0.5 rounded border text-[10px] font-bold ${badgeClass}`}>
                  {healthLabel}
                </span>
              </div>

              <div className="flex items-baseline gap-1 font-mono">
                <span
                  className={`text-sm font-extrabold ${
                    !meters.running
                      ? "text-zinc-500"
                      : health === "critical"
                      ? "text-rose-300"
                      : health === "warn"
                      ? "text-amber-300"
                      : "text-emerald-300"
                  }`}
                >
                  {meters.running ? `${totalMs.toFixed(0)} ms` : "-- ms"}
                </span>
                <span className="text-[10px] text-zinc-500">pipeline</span>
              </div>

              <div className="flex flex-wrap items-center gap-2 text-[10.5px] font-mono text-zinc-400">
                <span className="px-1.5 py-0.5 rounded bg-black/25 border border-white/5">
                  In {inMs.toFixed(1)}ms
                </span>
                <span className="px-1.5 py-0.5 rounded bg-black/25 border border-white/5 inline-flex items-center gap-1.5">
                  <span className={meters.running ? dspColor : "text-zinc-400"}>
                    DSP {dspMs.toFixed(1)}/10ms
                  </span>
                  <span className="w-10 h-1.5 rounded-full bg-zinc-800 overflow-hidden inline-block">
                    <span
                      className={`block h-full transition-all ${dspBarColor}`}
                      style={{ width: `${meters.running ? dspPct : 0}%` }}
                    />
                  </span>
                </span>
                <span className="px-1.5 py-0.5 rounded bg-black/25 border border-white/5">
                  Algo {algoMs.toFixed(0)}ms
                </span>
                <span className="px-1.5 py-0.5 rounded bg-black/25 border border-white/5">
                  Out {outMs.toFixed(1)}ms
                </span>
              </div>
            </div>

            <div className="flex flex-wrap items-center gap-2 text-[10.5px]">
              <span
                className={`font-mono px-1.5 py-0.5 rounded border ${
                  underruns > 0
                    ? "bg-amber-500/10 border-amber-500/30 text-amber-200"
                    : "bg-black/20 border-white/5 text-zinc-400"
                }`}
                title={
                  IS_LINUX
                    ? "PipeWire/PulseAudio output buffer underruns"
                    : "WASAPI output buffer underruns (smoothed click-free)"
                }
              >
                Underruns: {underruns}
              </span>
              <span
                className={`font-mono px-1.5 py-0.5 rounded border ${
                  trims > 0
                    ? "bg-cyan-500/10 border-cyan-500/30 text-cyan-200"
                    : "bg-black/20 border-white/5 text-zinc-400"
                }`}
                title="Automatic stale-buffer trims that prevented voice lag buildup"
              >
                Drift Trims: {trims}
              </span>
              {recoveries > 0 && (
                <span
                  className="font-mono px-1.5 py-0.5 rounded border bg-emerald-500/10 border-emerald-500/30 text-emerald-200"
                  title={meters.last_recovery_reason || "Automatic sleep/wake & USB recoveries"}
                >
                  Recovered: {recoveries}x
                </span>
              )}
              {(underruns > 0 || trims > 0) && (
                <button
                  type="button"
                  onClick={handleResetLatencyStats}
                  className="px-2 py-0.5 rounded bg-white/5 hover:bg-white/10 border border-white/10 text-zinc-300 font-semibold"
                >
                  Reset
                </button>
              )}
              <button
                type="button"
                disabled={resyncingAudio}
                onClick={handleResyncAudio}
                className="flex items-center gap-1 px-2.5 py-1 rounded-md bg-indigo-500/15 hover:bg-indigo-500/25 border border-indigo-400/35 text-[11px] font-semibold text-indigo-200 transition disabled:opacity-50"
                title="Instantly reconnect Mic & Audio Router streams and clear latency drift"
              >
                <RefreshCw className={`w-3 h-3 ${resyncingAudio ? "animate-spin" : ""}`} />
                {resyncingAudio ? "Resyncing..." : "Resync"}
              </button>
            </div>
          </div>
        );
      })()}

      {recoveryNotice && (
        <div
          className={`flex items-center justify-between gap-2 text-xs px-4 py-2 rounded-lg border ${
            recoveryNotice.kind === "recovered"
              ? "bg-emerald-500/10 border-emerald-500/30 text-emerald-200"
              : recoveryNotice.kind === "recovering"
              ? "bg-cyan-500/10 border-cyan-400/35 text-cyan-200"
              : "bg-rose-500/15 border-rose-500/30 text-rose-200"
          }`}
        >
          <span>{recoveryNotice.message}</span>
          <button
            type="button"
            onClick={() => setRecoveryNotice(null)}
            className="text-current opacity-70 hover:opacity-100"
            aria-label="Dismiss audio recovery notice"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>
      )}

      {(meters.running || meters.recovering) && (
        <div className="text-[11px] font-mono text-zinc-400 px-1 truncate">
          Chain: <span className="text-zinc-300">{meters.route_status}</span>
        </div>
      )}

      {cableRepairNote && (
        <div
          className={`flex items-center justify-between gap-2 text-xs px-4 py-2 rounded-lg border ${
            cableRepairNote.ok
              ? "bg-emerald-500/10 border-emerald-500/30 text-emerald-200"
              : "bg-amber-500/15 border-amber-500/30 text-amber-200"
          }`}
        >
          <span>{cableRepairNote.msg}</span>
          <button
            type="button"
            onClick={() => setCableRepairNote(null)}
            className="text-current opacity-70 hover:opacity-100"
            aria-label="Dismiss cable sync notice"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>
      )}

      {error && (
        <div className="bg-rose-500/15 border border-rose-500/30 text-rose-300 text-xs px-4 py-2 rounded-lg">
          {error}
        </div>
      )}

      {/* SONAR TOP ROW: PRESET | FAVORITES (X/9) | TEST */}
      <div className="grid grid-cols-1 lg:grid-cols-12 gap-3">
        {/* PRESET */}
        <div ref={presetWrapRef} className="lg:col-span-4 space-y-1.5 relative">
          <div className="flex items-center justify-between text-[10px] font-bold tracking-wider text-zinc-400 uppercase">
            <span className="flex items-center gap-1.5">
              <span className="w-1.5 h-1.5 rounded-full bg-emerald-400" /> PRESET ({presets.length})
            </span>
            <button
              onClick={() => setSaveModalOpen((v) => !v)}
              className="flex items-center gap-1 text-indigo-300 hover:text-indigo-200 normal-case"
            >
              <Save className="w-3 h-3" /> Save Custom
            </button>
          </div>

          <div className="flex gap-1.5 h-[74px]">
            <div className="flex-1 bg-[#232730] border border-white/10 rounded-lg p-2.5 flex items-center gap-3 min-w-0">
              <div className="w-11 h-11 rounded-md bg-[#5b6ef5] flex items-center justify-center flex-shrink-0">
                <Radio className="w-5 h-5 text-white" />
              </div>
              <div className="flex-1 min-w-0">
                <div className="text-xs font-semibold text-zinc-100 truncate">
                  {activePreset?.name ?? "Custom"}
                </div>
                <div className="text-[10px] text-zinc-400 mt-0.5">
                  {activePreset?.is_custom ? "User Preset" : "Sonar Preset"}
                </div>
              </div>
              <button
                onClick={() => activePreset && toggleFavorite(activePreset.name)}
                className="p-1.5 text-zinc-400 hover:text-amber-400"
                title="Pin to Favorites"
              >
                <Star
                  className={`w-4 h-4 ${
                    activePreset && favorites.includes(activePreset.name)
                      ? "fill-amber-400 text-amber-400"
                      : ""
                  }`}
                />
              </button>
            </div>
            <button
              onClick={() => setPickerOpen((v) => !v)}
              className="w-12 bg-[#232730] hover:bg-[#2d323e] border border-white/10 rounded-lg flex items-center justify-center text-zinc-200"
              title="Browse all presets"
            >
              <Search className="w-5 h-5" />
            </button>
          </div>

          {saveModalOpen && (
            <div className="absolute left-0 top-[96px] z-30 w-72 bg-[#1c2028] border border-white/15 rounded-xl shadow-2xl p-3 space-y-2">
              <div className="text-xs font-bold">Save Current Settings as Preset</div>
              <input
                value={newPresetName}
                onChange={(e) => setNewPresetName(e.target.value)}
                placeholder="e.g. My SM7B Night Mode"
                className="w-full bg-[#13161c] border border-white/10 rounded-md px-2.5 py-1.5 text-xs"
              />
              <div className="flex justify-end gap-2">
                <button
                  onClick={() => setSaveModalOpen(false)}
                  className="px-2.5 py-1 text-xs text-zinc-400"
                >
                  Cancel
                </button>
                <button
                  onClick={handleSaveCustomPreset}
                  className="px-3 py-1 rounded bg-[#5b6ef5] text-xs font-semibold text-white"
                >
                  Save
                </button>
              </div>
            </div>
          )}

          {pickerOpen && (
            <div className="absolute left-0 top-[96px] z-30 w-80 bg-[#1c2028] border border-white/15 rounded-xl shadow-2xl p-3 space-y-2">
              <div className="flex items-center justify-between">
                <span className="text-xs font-bold text-zinc-200">
                  Presets ({presets.length})
                </span>
                <button onClick={() => setPickerOpen(false)} className="text-zinc-400 hover:text-white">
                  <X className="w-4 h-4" />
                </button>
              </div>
              <input
                value={pickerQuery}
                onChange={(e) => setPickerQuery(e.target.value)}
                placeholder="Search presets..."
                className="w-full bg-[#13161c] border border-white/10 rounded-md px-2.5 py-1.5 text-xs"
              />
              <div className="max-h-60 overflow-y-auto space-y-1">
                {presets
                  .filter((p) => p.name.toLowerCase().includes(pickerQuery.toLowerCase()))
                  .map((p) => (
                    <button
                      key={p.id}
                      onClick={() => handleApplyPreset(p.id)}
                      className={`w-full text-left px-2.5 py-2 rounded-md text-xs flex items-center justify-between ${
                        p.id === settings.active_preset_id
                          ? "bg-[#5b6ef5] text-white font-semibold"
                          : "hover:bg-white/5 text-zinc-300"
                      }`}
                    >
                      <span>{p.name}</span>
                      <span className="text-[10px] opacity-75">
                        {p.is_custom ? "Custom" : `AI ${Math.round(p.ai_noise_canceling.mix * 100)}%`}
                      </span>
                    </button>
                  ))}
              </div>
            </div>
          )}
        </div>

        {/* FAVORITES (X/9) */}
        <div className="lg:col-span-6 space-y-1.5">
          <div className="text-[10px] font-bold tracking-wider text-zinc-400 uppercase">
            FAVORITES ({favorites.length}/9)
          </div>
          <div className="bg-[#232730] border border-white/10 rounded-lg p-1.5 grid grid-cols-9 gap-1.5 h-[74px]">
            {Array.from({ length: 9 }).map((_, idx) => {
              const favName = favorites[idx];
              const presetObj = presets.find((p) => p.name === favName);
              if (!presetObj) {
                return (
                  <button
                    key={idx}
                    onClick={() => setPickerOpen(true)}
                    className="rounded-md border border-dashed border-white/15 bg-[#1b1e25] hover:border-white/30 transition"
                  />
                );
              }
              const isActive = presetObj.id === settings.active_preset_id;
              return (
                <button
                  key={presetObj.id}
                  onClick={() => handleApplyPreset(presetObj.id)}
                  className={`relative rounded-md bg-[#5264e8] hover:bg-[#6072f5] p-1.5 flex flex-col justify-between text-left overflow-hidden transition border-b-[3px] ${
                    isActive
                      ? "border-b-cyan-300 ring-1 ring-cyan-300/40"
                      : "border-b-transparent opacity-85"
                  }`}
                >
                  <Radio className="w-3 h-3 text-white/75 self-end" />
                  <span className="text-[9px] leading-tight font-semibold text-white line-clamp-2">
                    {presetObj.name}
                  </span>
                </button>
              );
            })}
          </div>
        </div>

        {/* LIVE MONITOR (HEAR MYSELF) */}
        <div className="lg:col-span-2 space-y-1.5">
          <div className="flex items-center justify-between text-[10px] font-bold tracking-wider text-zinc-400 uppercase">
            <span>LIVE MONITOR</span>
            <span
              className={`font-mono ${
                !meters.monitoring
                  ? "text-zinc-500"
                  : settings.bypass
                  ? "text-amber-300"
                  : "text-cyan-400"
              }`}
            >
              {!meters.monitoring ? "OFF" : settings.bypass ? "RAW MIC" : "FILTERED"}
            </span>
          </div>
          <div className="bg-[#232730] border border-white/10 rounded-lg p-1.5 flex flex-col gap-1 h-[74px]">
            <button
              type="button"
              onClick={handleToggleMonitor}
              disabled={togglingMonitor}
              title="Hear your live mic in your default headphones or speakers in real time"
              className={`flex-1 rounded flex flex-col items-center justify-center gap-0.5 px-2 text-[11px] font-semibold transition disabled:opacity-60 disabled:cursor-wait ${
                meters.monitoring
                  ? settings.bypass
                    ? "bg-amber-600/80 hover:bg-amber-500 text-white shadow-inner shadow-amber-300/20"
                    : "bg-cyan-600/90 hover:bg-cyan-500 text-white shadow-inner shadow-cyan-300/20"
                  : "bg-[#2d323e] hover:bg-[#383e4c] text-zinc-200"
              }`}
            >
              <div className="flex items-center gap-1.5">
                {meters.monitoring && (
                  <span className="w-2 h-2 rounded-full bg-emerald-300 animate-pulse" />
                )}
                <Headphones className="w-3.5 h-3.5" />
                <span>{meters.monitoring ? "Stop Hearing" : "Hear Myself"}</span>
              </div>
              {!meters.monitoring && (
                <span className="text-[9.5px] font-normal text-zinc-400">
                  Compare raw vs filtered live
                </span>
              )}
            </button>
            {meters.monitoring && (
              <button
                type="button"
                onClick={() => pushSettings({ ...settings, bypass: !settings.bypass }, false)}
                title="Flip between Raw unfiltered mic and Filtered AI mic while listening"
                className={`rounded py-0.5 px-2 text-[10px] font-bold transition border ${
                  settings.bypass
                    ? "bg-cyan-500/20 hover:bg-cyan-500/30 border-cyan-400/40 text-cyan-200"
                    : "bg-amber-500/20 hover:bg-amber-500/30 border-amber-400/40 text-amber-200"
                }`}
              >
                {settings.bypass ? "Switch to Filtered Mic" : "Switch to Raw Mic"}
              </button>
            )}
          </div>
        </div>
      </div>

      {/* BROADCAST STUDIO POLISH STRIP (SM7B + De-Esser + Low-Cut + Gentle Leveler) */}
      <div className="bg-gradient-to-r from-[#232732] to-[#1e2330] border border-indigo-500/25 rounded-xl p-4 space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <Sparkles className="w-4 h-4 text-cyan-400" />
            <span className="text-xs font-bold tracking-wider uppercase text-zinc-100">
              BROADCAST STUDIO POLISH (SM7B TONE • SPLIT-BAND DE-ESSER • AUTO-LEVELER)
            </span>
          </div>
          <div className="flex flex-wrap items-center gap-2 text-[11px]">
            <label className="flex items-center gap-1.5 cursor-pointer text-zinc-300">
              <input
                type="checkbox"
                checked={bc.low_cut_enabled}
                onChange={(e) =>
                  pushSettings({
                    ...settings,
                    broadcast: { ...bc, low_cut_enabled: e.target.checked },
                  })
                }
                className="accent-cyan-400"
              />
              24dB Sub-Rumble Low-Cut ({Math.round(bc.low_cut_hz)}Hz)
            </label>
            <InfoPopoverCard
              align="right"
              title="24dB Sub-Rumble Low-Cut"
              summary="Cuts deep, muddy vibrations below 85 Hz—like desk bumps, AC rumble, and PC fan hum—without thinning out your natural voice."
              detail="Uses a steep studio 24 dB/octave filter so low boominess is cleaned up before reaching your compressor or stream."
              sweetSpot="Keep ON for almost all setups"
            />
          </div>
        </div>

        <div className="grid grid-cols-1 md:grid-cols-3 gap-3 pt-1">
          {/* SM7B Capsule Voicing + Triode Warmth */}
          <div className="bg-[#181b22] border border-white/10 rounded-lg p-3 space-y-2">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-1.5">
                <span className="text-xs font-semibold text-zinc-200">
                  SM7B Capsule &amp; Warmth
                </span>
                <InfoPopoverCard
                  align="left"
                  title="SM7B Capsule & Warmth"
                  summary="Gives bright USB condenser mics (like Fifine, HyperX, or Yeti) the warm, deep podcast tone of a Shure SM7B dynamic mic."
                  detail="Adds rich 145 Hz chest weight, scoops out 380 Hz bedroom boxiness, and smooths harsh 7.8 kHz+ top-end fizz with subtle transformer warmth."
                  sweetSpot="35% – 55% for radio warmth"
                />
              </div>
              <SonarToggle
                checked={bc.sm7b_warmth_enabled}
                onChange={(v) =>
                  pushSettings({ ...settings, broadcast: { ...bc, sm7b_warmth_enabled: v } })
                }
              />
            </div>
            <div className="flex items-center gap-2">
              <input
                type="range"
                min={0}
                max={1}
                step={0.01}
                disabled={!bc.sm7b_warmth_enabled}
                value={bc.warmth_amount}
                onChange={(e) =>
                  pushSettings(
                    {
                      ...settings,
                      broadcast: { ...bc, warmth_amount: parseFloat(e.target.value) },
                    },
                    false
                  )
                }
                className="flex-1 accent-[#5b6ef5]"
              />
              <span className="text-[11px] font-mono text-zinc-300 w-10 text-right">
                {Math.round(bc.warmth_amount * 100)}%
              </span>
            </div>
            <div className="text-[10px] text-zinc-500">
              Podcast chest warmth + 380Hz boxiness cut + smooth top-end
            </div>
          </div>

          {/* dbx 902 Relative De-Esser */}
          <div className="bg-[#181b22] border border-white/10 rounded-lg p-3 space-y-2">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-1.5">
                <span className="text-xs font-semibold text-zinc-200">dbx-902 De-Esser</span>
                <InfoPopoverCard
                  align="center"
                  title="dbx-902 Split-Band De-Esser"
                  summary="Softens sharp, piercing 'S', 'SH', and 'CH' sounds so they never sound harsh in your viewers' headphones."
                  detail="Tracks sibilance relative to your voice level—working smoothly whether you whisper or shout, without giving you a lisp."
                  sweetSpot="45% – 60% (aim for -2 to -5 dB on 'S')"
                />
              </div>
              <div className="flex items-center gap-2">
                <span className="text-[10px] font-mono text-cyan-300">
                  -{meters.deesser_gr_db.toFixed(1)} dB
                </span>
                <SonarToggle
                  checked={bc.deesser_enabled}
                  onChange={(v) =>
                    pushSettings({ ...settings, broadcast: { ...bc, deesser_enabled: v } })
                  }
                />
              </div>
            </div>
            <div className="flex items-center gap-2">
              <input
                type="range"
                min={0}
                max={1}
                step={0.01}
                disabled={!bc.deesser_enabled}
                value={bc.deesser_amount}
                onChange={(e) =>
                  pushSettings(
                    {
                      ...settings,
                      broadcast: { ...bc, deesser_amount: parseFloat(e.target.value) },
                    },
                    false
                  )
                }
                className="flex-1 accent-[#5b6ef5]"
              />
              <span className="text-[11px] font-mono text-zinc-300 w-10 text-right">
                {Math.round(bc.deesser_amount * 100)}%
              </span>
            </div>
            <div className="text-[10px] text-zinc-500">
              Phase-clean &gt;4.8 kHz sibilance tamer (whisper &amp; shout safe)
            </div>
          </div>

          {/* Gentle Speech-Gated Broadcast AGC */}
          <div className="bg-[#181b22] border border-white/10 rounded-lg p-3 space-y-2">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-1.5">
                <span className="text-xs font-semibold text-zinc-200">
                  Gentle LUFS Auto-Leveler
                </span>
                <InfoPopoverCard
                  align="right"
                  title="Gentle LUFS Auto-Leveler"
                  summary="Keeps your voice at a steady, comfortable broadcast volume—gently lifting quiet speech and taming loud moments."
                  detail="Strictly speech-gated: freezes its gain whenever you pause so background room noise is never boosted between sentences."
                  sweetSpot="-18 to -16 LUFS (higher = louder)"
                />
              </div>
              <div className="flex items-center gap-2">
                <span className="text-[10px] font-mono text-emerald-300">
                  {meters.agc_gain_db >= 0
                    ? `+${meters.agc_gain_db.toFixed(1)}`
                    : meters.agc_gain_db.toFixed(1)}{" "}
                  dB
                </span>
                <SonarToggle
                  checked={bc.agc_enabled}
                  onChange={(v) =>
                    pushSettings({
                      ...settings,
                      broadcast: { ...bc, agc_enabled: v },
                    })
                  }
                />
              </div>
            </div>
            <div className="flex items-center gap-2">
              <input
                type="range"
                min={-24}
                max={-12}
                step={0.5}
                disabled={!bc.agc_enabled}
                value={bc.target_lufs}
                onChange={(e) =>
                  pushSettings(
                    {
                      ...settings,
                      broadcast: { ...bc, target_lufs: parseFloat(e.target.value) },
                    },
                    false
                  )
                }
                className="flex-1 accent-[#5b6ef5]"
              />
              <span className="text-[11px] font-mono text-zinc-300 w-16 text-right">
                {bc.target_lufs.toFixed(0)} LUFS
              </span>
            </div>
            <div className="text-[10px] text-zinc-500">
              Speech-gated BS.1770 hold (freezes gain during pauses)
            </div>
          </div>
        </div>
      </div>

      {/* EQUALIZER CARD */}
      <div className="bg-[#232730] border border-white/10 rounded-xl p-4 space-y-3">
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-3">
            <SonarToggle
              checked={settings.parametric_eq_enabled}
              onChange={(v) => pushSettings({ ...settings, parametric_eq_enabled: v })}
            />
            <span className="text-xs font-bold tracking-wider uppercase text-zinc-200">
              EQUALIZER
            </span>
            {selectedBand && (
              <span className="text-[11px] font-mono text-cyan-300 bg-[#181b22] px-2.5 py-0.5 rounded border border-white/10">
                Band {selectedBand.index}: {Math.round(selectedBand.frequency)} Hz •{" "}
                {selectedBand.gain >= 0
                  ? `+${selectedBand.gain.toFixed(1)}`
                  : selectedBand.gain.toFixed(1)}{" "}
                dB • Q {selectedBand.q.toFixed(2)} ({selectedBand.filter_type})
              </span>
            )}
          </div>
          <button
            onClick={() => {
              const flat = presets.find((p) => p.name === "Flat");
              if (flat) handleApplyPreset(flat.id);
            }}
            className="flex items-center gap-1 text-[11px] text-zinc-400 hover:text-white"
          >
            <RotateCcw className="w-3.5 h-3.5" /> Reset Flat
          </button>
        </div>

        <div className="grid grid-cols-6 text-center text-[10px] font-bold tracking-wider text-zinc-400 bg-[#1b1f27] border border-white/5 rounded-t-lg py-1.5">
          <span>SUB BASS</span>
          <span>BASS</span>
          <span>LOW MIDS</span>
          <span>MID RANGE</span>
          <span>UPPER MIDS</span>
          <span>HIGHS</span>
        </div>

        <div className="relative bg-[#181b22] border border-white/5 rounded-b-lg overflow-hidden select-none">
          <svg
            ref={svgRef}
            viewBox={`0 0 ${W} ${H}`}
            className="w-full h-[215px] block cursor-crosshair"
            onPointerMove={handleSvgPointerMove}
            onPointerUp={finishEqDrag}
            onPointerCancel={finishEqDrag}
          >
            {[12, 6, 0, -6, -12].map((db) => {
              const y = dbToY(db, H);
              return (
                <g key={db}>
                  <line
                    x1={0}
                    y1={y}
                    x2={W}
                    y2={y}
                    stroke={db === 0 ? "rgba(255,255,255,0.16)" : "rgba(255,255,255,0.06)"}
                    strokeWidth={db === 0 ? 1.2 : 1}
                  />
                  <text x={8} y={y - 4} fill="#71717a" fontSize={10} fontFamily="monospace">
                    {db > 0 ? `+${db} dB` : `${db} dB`}
                  </text>
                </g>
              );
            })}

            {GRAPH_FREQS.map((f) => {
              const x = freqToX(f, W);
              return (
                <g key={f}>
                  <line x1={x} y1={0} x2={x} y2={H} stroke="rgba(255,255,255,0.05)" strokeWidth={1} />
                  <text x={x + 4} y={H - 6} fill="#71717a" fontSize={10} fontFamily="monospace">
                    {f >= 1000 ? `${f / 1000}kHz` : `${f}Hz`}
                  </text>
                </g>
              );
            })}

            <path
              d={curvePath}
              fill="none"
              stroke={settings.parametric_eq_enabled ? "#e4e4e7" : "#52525b"}
              strokeWidth={2}
            />

            {settings.filters.map((band, idx) => {
              if (!band.enabled) return null;
              const cx = freqToX(band.frequency, W);
              const cy = dbToY(band.filter_type === "highPass" ? 0 : band.gain, H);
              const color = DOT_COLORS[idx % DOT_COLORS.length];
              const isSelected = selectedBandIdx === idx || draggingIdx === idx;
              return (
                <g
                  key={band.index}
                  className="cursor-grab active:cursor-grabbing"
                  onPointerDown={(e) => {
                    e.stopPropagation();
                    svgRef.current?.setPointerCapture(e.pointerId);
                    setSelectedBandIdx(idx);
                    setDraggingIdx(idx);
                  }}
                >
                  {isSelected && <circle cx={cx} cy={cy} r={11} fill={color} opacity={0.25} />}
                  <circle
                    cx={cx}
                    cy={cy}
                    r={isSelected ? 6.5 : 5}
                    fill={color}
                    stroke="#181b22"
                    strokeWidth={1.5}
                  />
                </g>
              );
            })}
          </svg>
        </div>
      </div>

      {/* CLEARCAST AI NOISE CANCELLATION CARD */}
      <div className="bg-[#232730] border border-white/10 rounded-xl p-4 space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex flex-wrap items-center gap-3">
            <SonarToggle
              checked={aiOn}
              onChange={(v) =>
                pushSettings({
                  ...settings,
                  ai_noise_canceling: { ...settings.ai_noise_canceling, enabled: v },
                })
              }
            />
            <span className="text-xs font-bold tracking-wider uppercase text-zinc-200">
              CLEARCAST AI + HUSH SPEAKER ISOLATION
            </span>
            <div className="flex items-center bg-[#181b22] border border-white/10 rounded-md p-0.5 text-[10px] font-bold">
              <button
                type="button"
                onClick={() =>
                  pushSettings({
                    ...settings,
                    ai_noise_canceling: { ...settings.ai_noise_canceling, engine: "deepfilter" },
                  })
                }
                className={`px-2 py-0.5 rounded transition ${
                  (settings.ai_noise_canceling.engine ?? "deepfilter") !== "rnnoise"
                    ? "bg-[#5b6ef5] text-white"
                    : "text-zinc-400 hover:text-zinc-200"
                }`}
              >
                Studio (DeepFilterNet3 48kHz + PostFilter)
              </button>
              <button
                type="button"
                onClick={() =>
                  pushSettings({
                    ...settings,
                    ai_noise_canceling: { ...settings.ai_noise_canceling, engine: "rnnoise" },
                  })
                }
                className={`px-2 py-0.5 rounded transition ${
                  settings.ai_noise_canceling.engine === "rnnoise"
                    ? "bg-[#5b6ef5] text-white"
                    : "text-zinc-400 hover:text-zinc-200"
                }`}
              >
                Lite (RNNoise 10ms)
              </button>
            </div>
          </div>
          <span className="text-xs font-mono text-cyan-300">
            {aiOn
              ? `Primary Voice ${Math.round(meters.primary_speaker_prob * 100)}% • SNR ${meters.lsnr_db.toFixed(1)} dB`
              : "Off"}
          </span>
        </div>

        <div className="flex items-center gap-5 pt-1">
          <svg viewBox="0 0 200 52" className="w-48 h-12 flex-shrink-0">
            <path
              d={wavePath}
              fill="none"
              stroke={aiOn ? "#2dd4bf" : "#52525b"}
              strokeWidth={2.2}
              strokeLinecap="round"
            />
          </svg>
          <span className="text-xs text-zinc-400">Min</span>
          <input
            type="range"
            min={0}
            max={1}
            step={0.01}
            disabled={!aiOn}
            value={settings.ai_noise_canceling.mix}
            onChange={(e) =>
              pushSettings(
                {
                  ...settings,
                  ai_noise_canceling: {
                    ...settings.ai_noise_canceling,
                    mix: parseFloat(e.target.value),
                  },
                },
                false
              )
            }
            className="flex-1 accent-[#5b6ef5]"
          />
          <span className="text-xs text-zinc-400">Max</span>
        </div>
      </div>

      {/* BOTTOM 2-COLUMN SONAR GRID */}
      <div className="grid grid-cols-1 lg:grid-cols-2 gap-4">
        <div className="space-y-4">
          {/* NOISE REDUCTION */}
          <div
            className={`bg-[#232730] border border-white/10 rounded-xl p-4 space-y-3 ${
              aiOn ? "opacity-55" : ""
            }`}
          >
            <div>
              <div className="text-xs font-bold tracking-wider uppercase text-zinc-200">
                NOISE REDUCTION
              </div>
              {aiOn && (
                <div className="text-[11px] text-zinc-400 mt-0.5">
                  Disabled while Clearcast AI noise cancellation is active
                </div>
              )}
            </div>

            <div className="flex items-center gap-3">
              <SonarToggle
                disabled={aiOn}
                checked={settings.noise_reduction.enabled}
                onChange={(v) =>
                  pushSettings({
                    ...settings,
                    noise_reduction: { ...settings.noise_reduction, enabled: v },
                  })
                }
              />
              <span className="text-xs text-zinc-300 w-20">Background</span>
              <input
                type="range"
                min={0}
                max={1}
                step={0.01}
                disabled={aiOn || !settings.noise_reduction.enabled}
                value={settings.noise_reduction.background}
                onChange={(e) =>
                  pushSettings(
                    {
                      ...settings,
                      noise_reduction: {
                        ...settings.noise_reduction,
                        background: parseFloat(e.target.value),
                      },
                    },
                    false
                  )
                }
                className="flex-1 accent-[#5b6ef5]"
              />
              <span className="text-xs font-mono text-zinc-300 bg-[#181b22] px-2 py-1 rounded w-12 text-center">
                {settings.noise_reduction.background.toFixed(2)}
              </span>
            </div>

            <div className="flex items-center gap-3">
              <SonarToggle
                disabled={aiOn}
                checked={settings.noise_reduction.impact_enabled}
                onChange={(v) =>
                  pushSettings({
                    ...settings,
                    noise_reduction: { ...settings.noise_reduction, impact_enabled: v },
                  })
                }
              />
              <span className="text-xs text-zinc-300 w-20">Impact</span>
              <input
                type="range"
                min={0}
                max={1}
                step={0.01}
                disabled={aiOn || !settings.noise_reduction.impact_enabled}
                value={settings.noise_reduction.impact}
                onChange={(e) =>
                  pushSettings(
                    {
                      ...settings,
                      noise_reduction: {
                        ...settings.noise_reduction,
                        impact: parseFloat(e.target.value),
                      },
                    },
                    false
                  )
                }
                className="flex-1 accent-[#5b6ef5]"
              />
              <span className="text-xs font-mono text-zinc-300 bg-[#181b22] px-2 py-1 rounded w-12 text-center">
                {settings.noise_reduction.impact.toFixed(2)}
              </span>
            </div>
          </div>

          {/* COMPRESSOR */}
          <div className="bg-[#232730] border border-white/10 rounded-xl p-4 space-y-3">
            <div className="flex items-center justify-between">
              <div className="flex items-center gap-3">
                <SonarToggle
                  checked={settings.compressor.enabled}
                  onChange={(v) =>
                    pushSettings({
                      ...settings,
                      compressor: { ...settings.compressor, enabled: v },
                    })
                  }
                />
                <span className="text-xs font-bold tracking-wider uppercase text-zinc-200">
                  OPTICAL COMPRESSOR
                </span>
              </div>
              <span className="text-[11px] font-mono text-amber-300">
                GR: -{meters.gain_reduction_db.toFixed(1)} dB
              </span>
            </div>

            <div className="flex items-center gap-3">
              <span className="text-xs text-zinc-400 w-14">Level</span>
              <input
                type="range"
                min={0}
                max={1}
                step={0.01}
                disabled={!settings.compressor.enabled}
                value={settings.compressor.amount}
                onChange={(e) =>
                  pushSettings(
                    {
                      ...settings,
                      compressor: { ...settings.compressor, amount: parseFloat(e.target.value) },
                    },
                    false
                  )
                }
                className="flex-1 accent-[#5b6ef5]"
              />
              <span className="text-xs font-mono text-zinc-300 bg-[#181b22] px-2 py-1 rounded w-12 text-center">
                {settings.compressor.amount.toFixed(2)}
              </span>
            </div>
          </div>
        </div>

        {/* Right Column: 5ms LOOKAHEAD HYSTERESIS EXPANDER / NOISE GATE */}
        <div className="bg-[#232730] border border-white/10 rounded-xl p-4 space-y-4">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-3">
              <SonarToggle
                checked={settings.noise_gate.enabled}
                onChange={(v) =>
                  pushSettings({
                    ...settings,
                    noise_gate: { ...settings.noise_gate, enabled: v },
                  })
                }
              />
              <span className="text-xs font-bold tracking-wider uppercase text-zinc-200">
                5ms LOOKAHEAD HYSTERESIS EXPANDER / GATE
              </span>
            </div>
            <div className="flex items-center gap-2 text-[11px] font-mono">
              <span className="text-zinc-400">Floor {meters.noise_floor_db.toFixed(0)} dB</span>
              <span
                className={`px-2 py-0.5 rounded font-bold ${
                  meters.gate_open
                    ? "bg-emerald-500/20 text-emerald-300"
                    : "bg-zinc-700 text-zinc-400"
                }`}
              >
                {meters.gate_open ? "OPEN" : "EXPANDER"}
              </span>
            </div>
          </div>

          <div className="flex items-center gap-3">
            <span className="text-xs text-zinc-400 w-16">Open At</span>
            <input
              type="range"
              min={-60}
              max={0}
              step={0.5}
              disabled={!settings.noise_gate.enabled || settings.noise_gate.auto_enabled}
              value={settings.noise_gate.threshold_db}
              onChange={(e) =>
                pushSettings(
                  {
                    ...settings,
                    noise_gate: {
                      ...settings.noise_gate,
                      threshold_db: parseFloat(e.target.value),
                    },
                  },
                  false
                )
              }
              className="flex-1 accent-[#5b6ef5]"
            />
            <span className="text-xs font-mono text-zinc-300 bg-[#181b22] px-2 py-1 rounded w-16 text-center">
              {settings.noise_gate.threshold_db.toFixed(1)} dB
            </span>
          </div>

          <label className="flex items-center gap-2.5 text-xs text-zinc-300 cursor-pointer">
            <input
              type="checkbox"
              checked={settings.noise_gate.auto_enabled}
              onChange={(e) =>
                pushSettings({
                  ...settings,
                  noise_gate: { ...settings.noise_gate, auto_enabled: e.target.checked },
                })
              }
              className="w-4 h-4 accent-[#5b6ef5] rounded"
            />
            Automatically compute threshold (300Hz–3.8kHz vocal bandpass + 6dB hysteresis)
          </label>

          <label className="flex items-center gap-2.5 text-xs text-cyan-200 cursor-pointer">
            <input
              type="checkbox"
              checked={settings.noise_gate.speech_only ?? true}
              onChange={(e) =>
                pushSettings({
                  ...settings,
                  noise_gate: { ...settings.noise_gate, speech_only: e.target.checked },
                })
              }
              className="w-4 h-4 accent-cyan-400 rounded"
            />
            Hush AVX2 Primary-Speaker Lock (rejects snoring, distant voices, breaths &amp; clicks)
          </label>

          <div className="pt-1 space-y-1">
            <div className="flex justify-between text-[10px] font-mono text-zinc-400">
              <span>Live Mic: {meters.input_db.toFixed(1)} dB</span>
              <span>Closes 6 dB below Open threshold (zero word-tail chop)</span>
            </div>
            <div className="relative h-2 bg-[#181b22] rounded-full overflow-hidden border border-white/5">
              <div
                className={`h-full transition-all duration-75 ${
                  meters.gate_open ? "bg-emerald-400" : "bg-zinc-600"
                }`}
                style={{
                  width: `${Math.max(0, Math.min(100, ((meters.input_db + 60) / 60) * 100))}%`,
                }}
              />
              {!settings.noise_gate.auto_enabled && (
                <div
                  className="absolute top-0 bottom-0 w-0.5 bg-amber-400"
                  style={{
                    left: `${Math.max(
                      0,
                      Math.min(100, ((settings.noise_gate.threshold_db + 60) / 60) * 100)
                    )}%`,
                  }}
                />
              )}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
