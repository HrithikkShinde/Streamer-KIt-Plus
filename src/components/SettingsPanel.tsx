import { useEffect, useRef, useState, type MouseEvent, type ReactNode } from "react";
import { isInteractiveRuntime, isTauriRuntime, safeInvoke as invoke, safeListen as listen } from "../utils/tauriBridge";
import {
  Settings,
  Mic,
  Minimize2,
  Power,
  Zap,
  Lock,
  CheckCircle2,
  ExternalLink,
  Download,
  RefreshCw,
  RotateCcw,
  AlertTriangle,
  Shield,
  ShieldCheck,
  Keyboard,
  ChevronDown,
  ChevronRight,
  HardDrive,
  Upload,
  FolderSync,
  Save,
  Volume2,
  Unlock,
} from "lucide-react";
import type {
  AppGlobalSettings,
  HwMicStatus,
  ReleaseEntry,
  StreamerModeStatus,
  UpdateCheckResult,
} from "../types";

const MAX_ROLLBACK_VERSIONS = 2;
const UPDATE_CHECK_TTL_MS = 5 * 60 * 1000;
const DEFAULT_REPO_SLUG = "HrithikkShinde/Streamer-KIt-Plus";
const IS_LINUX =
  typeof navigator !== "undefined" && /linux/i.test(navigator.userAgent);

function isRollingReleaseTag(tag: string): boolean {
  const normalized = tag.trim().toLowerCase();
  return (
    normalized === "latest-build" ||
    normalized === "linux-latest" ||
    normalized === "windows-latest"
  );
}

let settingsCache: AppGlobalSettings | null = null;
let hwMicCache: HwMicStatus | null = null;
let updateCheckCache: { result: UpdateCheckResult; fetchedAt: number } | null = null;

function formatVersionLabel(tag: string, rawName?: string, buildNumber?: number | null): string {
  const trimmedTag = tag.trim().replace(/^linux-/i, "");
  const semver = trimmedTag.match(/^v?(\d+\.\d+(?:\.\d+)?)/i);
  const buildFromTag = trimmedTag.match(/build[.-](\d+)/i);
  const resolvedBuild = buildNumber ?? (buildFromTag ? Number(buildFromTag[1]) : null);
  if (semver) {
    return resolvedBuild !== null
      ? `v${semver[1]} (Build ${resolvedBuild})`
      : `v${semver[1]}`;
  }
  const cleaned = (rawName ?? "").trim();
  if (cleaned && !cleaned.endsWith("(Build") && !cleaned.endsWith("(")) {
    return cleaned;
  }
  return trimmedTag || "v0.1.0";
}

function formatReleaseDate(iso: string): string {
  if (!iso) return "";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "";
  return d.toLocaleDateString(undefined, {
    month: "short",
    day: "numeric",
    year: "numeric",
  });
}

function formatReleaseSize(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "";
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

const DISCORD_HOTKEY_OPTIONS = [
  "Ctrl+Shift+Alt+F9",
  "Ctrl+Shift+Alt+F10",
  "Ctrl+Shift+Alt+F11",
  "Ctrl+Shift+Alt+F12",
  "Ctrl+Shift+Alt+S",
];

interface SettingsPanelProps {
  onUpdateAvailable?: (tag: string | null) => void;
}

function Toggle({
  checked,
  onChange,
  label,
}: {
  checked: boolean;
  onChange: (v: boolean) => void;
  label?: string;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      onClick={() => onChange(!checked)}
      className={`relative inline-flex h-4 w-8 flex-shrink-0 items-center rounded-full transition-colors ${
        checked ? "bg-[#5b6ef5]" : "bg-[#383d48]"
      }`}
    >
      <span
        className={`inline-block h-3 w-3 transform rounded-full bg-white shadow transition-transform ${
          checked ? "translate-x-4" : "translate-x-0.5"
        }`}
      />
    </button>
  );
}

function SettingRow({
  title,
  hint,
  checked,
  onChange,
  icon,
}: {
  title: string;
  hint?: string;
  checked: boolean;
  onChange: (v: boolean) => void;
  icon?: ReactNode;
}) {
  return (
    <div className="flex items-center justify-between gap-3 py-1.5 first:pt-0 last:pb-0">
      <div className="flex items-start gap-2 min-w-0">
        {icon && <div className="mt-0.5 flex-shrink-0">{icon}</div>}
        <div className="min-w-0">
          <div className="text-xs font-semibold text-zinc-100 leading-tight">{title}</div>
          {hint && <div className="text-[11px] text-zinc-500 leading-snug mt-0.5">{hint}</div>}
        </div>
      </div>
      <Toggle checked={checked} onChange={onChange} label={title} />
    </div>
  );
}

export default function SettingsPanel({ onUpdateAvailable }: SettingsPanelProps = {}) {
  const [cfg, setCfg] = useState<AppGlobalSettings | null>(settingsCache);
  const [hwMic, setHwMic] = useState<HwMicStatus | null>(hwMicCache);
  const [savedBanner, setSavedBanner] = useState(false);
  const [errorBanner, setErrorBanner] = useState<string | null>(null);
  const [updateResult, setUpdateResult] = useState<UpdateCheckResult | null>(
    () => updateCheckCache?.result ?? null
  );
  const [checkingUpdates, setCheckingUpdates] = useState(false);
  const [installingTag, setInstallingTag] = useState<string | null>(null);
  const [confirmRollbackTag, setConfirmRollbackTag] = useState<string | null>(null);
  const [showRollbackHistory, setShowRollbackHistory] = useState(false);
  const [showReleaseNotes, setShowReleaseNotes] = useState(false);
  const [showDiscordGuide, setShowDiscordGuide] = useState(false);
  const [showVbCableTip, setShowVbCableTip] = useState(false);
  const [updateStatusMsg, setUpdateStatusMsg] = useState<{ ok: boolean; text: string } | null>(null);
  const [resyncingAudio, setResyncingAudio] = useState(false);
  const [resyncMsg, setResyncMsg] = useState<{ ok: boolean; text: string } | null>(null);
  const [unlockingAmp, setUnlockingAmp] = useState(false);
  const [ampMsg, setAmpMsg] = useState<{ ok: boolean; text: string } | null>(null);
  const [streamerStatus, setStreamerStatus] = useState<StreamerModeStatus | null>(null);
  const [autoFillCountdown, setAutoFillCountdown] = useState<number | null>(null);
  const [discordHelperMsg, setDiscordHelperMsg] = useState<{ ok: boolean; text: string } | null>(null);
  const [backupFolderInput, setBackupFolderInput] = useState(
    () => settingsCache?.auto_backup_folder || ""
  );
  const [backupBusy, setBackupBusy] = useState(false);
  const [backupMsg, setBackupMsg] = useState<{ ok: boolean; text: string } | null>(null);
  const restoreInputRef = useRef<HTMLInputElement | null>(null);
  const savedTimerRef = useRef<number | null>(null);
  const countdownIntervalRef = useRef<number | null>(null);
  const hwVolTimerRef = useRef<number | null>(null);
  const pendingHwVolRef = useRef<number | null>(null);
  const cfgSeqRef = useRef(0);
  const onUpdateAvailableRef = useRef(onUpdateAvailable);
  onUpdateAvailableRef.current = onUpdateAvailable;

  const checkForUpdates = async () => {
    setCheckingUpdates(true);
    setUpdateStatusMsg(null);
    try {
      const res = await invoke<UpdateCheckResult>("check_for_updates");
      updateCheckCache = { result: res, fetchedAt: Date.now() };
      setUpdateResult(res);
      onUpdateAvailableRef.current?.(
        res.update_available && res.latest ? res.latest.tag_name : null
      );
    } catch (e) {
      setUpdateStatusMsg({ ok: false, text: String(e) });
    } finally {
      setCheckingUpdates(false);
    }
  };

  const installVersion = async (release: ReleaseEntry) => {
    setInstallingTag(release.tag_name);
    setConfirmRollbackTag(null);
    setUpdateStatusMsg(null);
    try {
      const msg = await invoke<string>("install_release_version", {
        assetUrl: release.asset_url,
        assetName: release.asset_name,
        tagName: release.tag_name,
        expectedSha256: release.asset_sha256 ?? null,
      });
      setUpdateStatusMsg({ ok: true, text: msg });
    } catch (e) {
      setUpdateStatusMsg({ ok: false, text: String(e) });
    } finally {
      setInstallingTag(null);
    }
  };

  const handleResyncAudio = async () => {
    if (resyncingAudio) return;
    setResyncingAudio(true);
    setResyncMsg(null);
    try {
      const msg = await invoke<string>("resync_audio_engines");
      setResyncMsg({ ok: true, text: msg });
    } catch (e) {
      setResyncMsg({ ok: false, text: String(e) });
    } finally {
      setResyncingAudio(false);
    }
  };

  const handleUnlockAmp = async () => {
    if (unlockingAmp) return;
    setUnlockingAmp(true);
    setAmpMsg(null);
    try {
      const msg = await invoke<string>("unlock_linux_hardware_amp");
      setAmpMsg({ ok: true, text: msg });
    } catch (e) {
      setAmpMsg({ ok: false, text: String(e) });
    } finally {
      setUnlockingAmp(false);
    }
  };

  const handleSendDiscordKeybind = async (delaySecs: number) => {
    if (autoFillCountdown !== null) return;
    setDiscordHelperMsg(null);
    if (delaySecs > 0) {
      let remaining = delaySecs;
      setAutoFillCountdown(remaining);
      if (countdownIntervalRef.current !== null) clearInterval(countdownIntervalRef.current);
      countdownIntervalRef.current = window.setInterval(() => {
        remaining -= 1;
        if (remaining <= 0) {
          if (countdownIntervalRef.current !== null) {
            clearInterval(countdownIntervalRef.current);
            countdownIntervalRef.current = null;
          }
          setAutoFillCountdown(0);
        } else {
          setAutoFillCountdown(remaining);
        }
      }, 1000);
    } else {
      setAutoFillCountdown(0);
    }
    try {
      const msg = await invoke<string>("send_discord_keybind_after_delay", {
        delaySecs,
      });
      setDiscordHelperMsg({ ok: true, text: msg });
    } catch (e) {
      setDiscordHelperMsg({ ok: false, text: String(e) });
    } finally {
      if (countdownIntervalRef.current !== null) {
        clearInterval(countdownIntervalRef.current);
        countdownIntervalRef.current = null;
      }
      setAutoFillCountdown(null);
    }
  };

  const inDesktopRuntime = isInteractiveRuntime();

  useEffect(() => {
    if (!inDesktopRuntime) return;
    let cancelled = false;
    let hwInFlight = false;
    const loadFast = async () => {
      const [s, sm] = await Promise.all([
        invoke<AppGlobalSettings>("get_app_settings"),
        invoke<StreamerModeStatus>("get_streamer_mode_status").catch(() => null),
      ]);
      if (!cancelled) {
        settingsCache = s;
        setCfg(s);
        setBackupFolderInput(s.auto_backup_folder || "");
        if (sm) setStreamerStatus(sm);
      }
    };
    const loadHw = () => {
      invoke<HwMicStatus>("get_hw_mic_status")
        .then((m) => {
          if (!cancelled) {
            hwMicCache = m;
            setHwMic(m);
          }
        })
        .catch(() => {});
    };
    loadFast().catch((e) => {
      if (!cancelled) setErrorBanner(`Failed to load settings: ${String(e)}`);
    });
    loadHw();
    const hasFreshUpdateCache =
      updateCheckCache !== null &&
      Date.now() - updateCheckCache.fetchedAt < UPDATE_CHECK_TTL_MS;
    if (hasFreshUpdateCache && updateCheckCache) {
      setUpdateResult(updateCheckCache.result);
    } else {
      setCheckingUpdates(true);
      invoke<UpdateCheckResult>("check_for_updates")
        .then((res) => {
          updateCheckCache = { result: res, fetchedAt: Date.now() };
          if (!cancelled) {
            setUpdateResult(res);
            onUpdateAvailableRef.current?.(
              res.update_available && res.latest ? res.latest.tag_name : null
            );
          }
        })
        .catch((e) => {
          if (!cancelled) setUpdateStatusMsg({ ok: false, text: String(e) });
        })
        .finally(() => {
          if (!cancelled) setCheckingUpdates(false);
        });
    }
    const id = setInterval(() => {
      if (hwInFlight || cancelled || (typeof document !== "undefined" && document.hidden)) return;
      hwInFlight = true;
      Promise.all([
        invoke<HwMicStatus>("get_hw_mic_status"),
        invoke<StreamerModeStatus>("get_streamer_mode_status").catch(() => null),
      ])
        .then(([m, sm]) => {
          if (!cancelled) {
            if (pendingHwVolRef.current === null) {
              hwMicCache = m;
              setHwMic(m);
            }
            if (sm) setStreamerStatus(sm);
          }
        })
        .catch(() => {})
        .finally(() => {
          hwInFlight = false;
        });
    }, 2000);
    const unlistenPromise = listen("app-settings-updated", () => {
      if (!cancelled) {
        loadFast().catch(() => {});
        loadHw();
      }
    });
    const unlistenStreamer = listen<StreamerModeStatus>("streamer-mode-changed", (ev) => {
      if (!cancelled) setStreamerStatus(ev.payload);
    });
    return () => {
      cancelled = true;
      clearInterval(id);
      if (savedTimerRef.current !== null) clearTimeout(savedTimerRef.current);
      if (countdownIntervalRef.current !== null) clearInterval(countdownIntervalRef.current);
      if (hwVolTimerRef.current !== null) {
        clearTimeout(hwVolTimerRef.current);
        hwVolTimerRef.current = null;
      }
      const pendingHw = pendingHwVolRef.current;
      if (pendingHw !== null) {
        pendingHwVolRef.current = null;
        invoke("set_hw_mic_volume", { volumePct: pendingHw, lockVolume: null }).catch(() => {});
      }
      unlistenPromise.then((fn) => fn()).catch(() => {});
      unlistenStreamer.then((fn) => fn()).catch(() => {});
    };
  }, [inDesktopRuntime]);

  const pushCfg = async (next: AppGlobalSettings) => {
    const seq = ++cfgSeqRef.current;
    const prev = cfg;
    setErrorBanner(null);
    settingsCache = next;
    setCfg(next);
    try {
      const saved = await invoke<AppGlobalSettings>("update_app_settings", {
        settings: next,
      });
      if (cfgSeqRef.current !== seq) return;
      settingsCache = saved;
      setCfg(saved);
      invoke<HwMicStatus>("get_hw_mic_status")
        .then((m) => {
          if (pendingHwVolRef.current === null) {
            hwMicCache = m;
            setHwMic(m);
          }
        })
        .catch(() => {});
      setSavedBanner(true);
      if (savedTimerRef.current !== null) clearTimeout(savedTimerRef.current);
      savedTimerRef.current = window.setTimeout(() => {
        savedTimerRef.current = null;
        setSavedBanner(false);
      }, 1400);
    } catch (e) {
      if (cfgSeqRef.current === seq && prev) {
        settingsCache = prev;
        setCfg(prev);
      }
      setErrorBanner(String(e));
    }
  };

  const handleDownloadBackup = async () => {
    if (backupBusy) return;
    setBackupBusy(true);
    setBackupMsg(null);
    try {
      const jsonText = await invoke<string>("export_full_backup");
      const dateStamp = new Date().toISOString().slice(0, 10);
      const blob = new Blob([jsonText], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      try {
        const a = document.createElement("a");
        a.href = url;
        a.download = `streamer-kit-backup-${dateStamp}.json`;
        document.body.appendChild(a);
        a.click();
        document.body.removeChild(a);
      } finally {
        window.setTimeout(() => URL.revokeObjectURL(url), 1000);
      }
      setBackupMsg({
        ok: true,
        text: `Exported streamer-kit-backup-${dateStamp}.json (move into Google Drive / OneDrive to keep it safe across PC formats).`,
      });
    } catch (e) {
      setBackupMsg({ ok: false, text: `Export failed: ${String(e)}` });
    } finally {
      setBackupBusy(false);
    }
  };

  const MAX_BACKUP_FILE_BYTES = 8 * 1024 * 1024;

  const handleRestoreBackupFile = async (file: File | null) => {
    if (!file || backupBusy) return;
    if (file.size > MAX_BACKUP_FILE_BYTES) {
      setBackupMsg({ ok: false, text: "Restore failed: Backup file exceeds the 8 MB safety limit." });
      if (restoreInputRef.current) restoreInputRef.current.value = "";
      return;
    }
    setBackupBusy(true);
    setBackupMsg(null);
    try {
      const text = await file.text();
      const msg = await invoke<string>("import_full_backup", { backupJson: text });
      const fresh = await invoke<AppGlobalSettings>("get_app_settings");
      settingsCache = fresh;
      setCfg(fresh);
      setBackupFolderInput(fresh.auto_backup_folder || "");
      setBackupMsg({ ok: true, text: msg });
    } catch (e) {
      setBackupMsg({ ok: false, text: `Restore failed: ${String(e)}` });
    } finally {
      setBackupBusy(false);
      if (restoreInputRef.current) restoreInputRef.current.value = "";
    }
  };

  const handleSaveBackupFolder = async (alsoWriteNow: boolean) => {
    if (backupBusy) return;
    setBackupBusy(true);
    setBackupMsg(null);
    try {
      const cleaned = backupFolderInput.trim();
      const currentSettings = cfg ?? (await invoke<AppGlobalSettings>("get_app_settings"));
      const saved = await invoke<AppGlobalSettings>("update_app_settings", {
        settings: {
          ...currentSettings,
          auto_backup_folder: cleaned,
        },
      });
      settingsCache = saved;
      setCfg(saved);
      setBackupFolderInput(saved.auto_backup_folder || "");
      if (alsoWriteNow) {
        const writtenPath = await invoke<string>("save_backup_to_folder", {
          folderPath: cleaned,
        });
        setBackupMsg({ ok: true, text: `Saved backup to ${writtenPath}` });
      } else {
        setBackupMsg({
          ok: true,
          text: cleaned
            ? `Auto-backup folder saved (${cleaned}).`
            : "Auto-backup folder cleared.",
        });
      }
    } catch (e) {
      setBackupMsg({ ok: false, text: String(e) });
    } finally {
      setBackupBusy(false);
    }
  };

  const applyHwVolume = async (pct: number, lock?: boolean) => {
    setErrorBanner(null);
    pendingHwVolRef.current = null;
    if (hwVolTimerRef.current !== null) {
      clearTimeout(hwVolTimerRef.current);
      hwVolTimerRef.current = null;
    }
    try {
      const status = await invoke<HwMicStatus>("set_hw_mic_volume", {
        volumePct: pct,
        lockVolume: lock ?? null,
      });
      hwMicCache = status;
      setHwMic(status);
      setCfg((prev) => {
        if (!prev) return prev;
        const next = {
          ...prev,
          hw_mic_target_pct: status.target_pct,
          lock_hw_mic_volume: status.locked,
        };
        settingsCache = next;
        return next;
      });
    } catch (e) {
      setErrorBanner(String(e));
    }
  };

  const scheduleHwVolume = (pct: number) => {
    setCfg((prev) => (prev ? { ...prev, hw_mic_target_pct: pct } : prev));
    pendingHwVolRef.current = pct;
    if (hwVolTimerRef.current !== null) {
      clearTimeout(hwVolTimerRef.current);
    }
    hwVolTimerRef.current = window.setTimeout(() => {
      hwVolTimerRef.current = null;
      const target = pendingHwVolRef.current;
      if (target !== null) {
        void applyHwVolume(target);
      }
    }, 150);
  };

  const flushHwVolume = () => {
    if (pendingHwVolRef.current !== null) {
      void applyHwVolume(pendingHwVolRef.current);
    }
  };

  if (!inDesktopRuntime) {
    return (
      <div className="bg-[#1e222b] border border-white/10 rounded-xl p-6 space-y-2 text-zinc-200 max-w-4xl">
        <div className="flex items-center gap-2 text-sm font-bold">
          <Settings className="w-4 h-4 text-indigo-400" />
          App Settings — Desktop Runtime Required
        </div>
        <p className="text-xs text-zinc-400">
          Launch Streamer Kit on Windows via <span className="font-mono text-zinc-200">npm run tauri dev</span> or the Windows installer to configure System Tray behavior, Startup registry integration, and the 80% hardware mic lock.
        </p>
      </div>
    );
  }

  if (!cfg) {
    return <div className="text-zinc-400 text-sm p-6">Loading App Settings...</div>;
  }

  const repoSlug = updateResult?.current.repo_slug || DEFAULT_REPO_SLUG;
  const allReleasesUrl = `https://github.com/${repoSlug}/releases`;
  const platformReleasesUrl = IS_LINUX
    ? `https://github.com/${repoSlug}/releases/tag/linux-latest`
    : `https://github.com/${repoSlug}/releases/latest`;
  const currentLabel = updateResult
    ? formatVersionLabel(
        updateResult.current.current_build_tag,
        undefined,
        updateResult.current.current_build_number
      )
    : "v0.1.0";
  const latestUpdate =
    updateResult?.update_available && updateResult.latest ? updateResult.latest : null;
  const allOlderReleases = (updateResult?.releases ?? []).filter(
    (r) => r.is_older && !isRollingReleaseTag(r.tag_name)
  );
  const rollbackReleases = allOlderReleases.slice(0, MAX_ROLLBACK_VERSIONS);
  const archivedOlderCount = Math.max(0, allOlderReleases.length - rollbackReleases.length);
  const checkedTimeLabel = updateResult?.checked_at
    ? new Date(updateResult.checked_at).toLocaleTimeString(undefined, {
        hour: "numeric",
        minute: "2-digit",
      })
    : "";

  const openGitHubReleasesUrl = (url: string) => (e: MouseEvent<HTMLAnchorElement>) => {
    if (isTauriRuntime()) {
      e.preventDefault();
      invoke("open_external_link", { url }).catch(() => {});
    }
  };
  const handleOpenPlatformReleases = openGitHubReleasesUrl(platformReleasesUrl);
  const handleOpenAllReleases = openGitHubReleasesUrl(allReleasesUrl);

  return (
    <div className="max-w-5xl space-y-3 text-zinc-100 select-none pb-6">
      {/* Compact Header */}
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <Settings className="w-4 h-4 text-indigo-400" />
          <h1 className="text-base font-extrabold tracking-tight">App Settings</h1>
          <span className="hidden sm:inline text-xs text-zinc-500">
            · Tray, Discord Sync, 80% Mic Guard, Audio &amp; Updates
          </span>
        </div>

        <div className="flex items-center gap-2">
          {errorBanner && (
            <span className="text-xs font-semibold text-rose-400 max-w-xs truncate" title={errorBanner}>
              {errorBanner}
            </span>
          )}
          {savedBanner && (
            <span className="flex items-center gap-1 text-xs font-semibold text-emerald-400">
              <CheckCircle2 className="w-3.5 h-3.5" /> Saved
            </span>
          )}
          <button
            type="button"
            onClick={() => invoke("hide_main_to_tray").catch(() => {})}
            className="flex items-center gap-1.5 px-2.5 py-1 rounded-lg bg-[#252a34] hover:bg-[#303643] border border-white/10 text-xs font-semibold text-zinc-200 transition"
          >
            <Minimize2 className="w-3.5 h-3.5 text-indigo-400" />
            Send to Tray
          </button>
        </div>
      </div>

      {/* SOFTWARE UPDATES — Compact Top Strip (Highlighted in Emerald When Update Available) */}
      <div
        className={`rounded-xl px-3.5 py-2.5 space-y-2 border transition-colors ${
          latestUpdate
            ? "bg-emerald-500/10 border-emerald-400/40"
            : "bg-[#1e222b] border-white/10"
        }`}
      >
        <div className="flex flex-wrap items-center justify-between gap-2.5">
          <div className="min-w-0 flex flex-wrap items-center gap-x-2 gap-y-1 text-xs">
            <span className="font-bold text-zinc-100">Software Updates</span>
            {latestUpdate && (
              <span className="px-1.5 py-0.5 rounded bg-emerald-500/20 border border-emerald-400/40 text-[10px] font-bold text-emerald-300">
                Update
              </span>
            )}
            <span className="text-zinc-600" aria-hidden="true">·</span>

            {checkingUpdates && !updateResult ? (
              <span className="inline-flex items-center gap-1.5 text-zinc-400">
                <RefreshCw className="w-3 h-3 animate-spin text-indigo-400" />
                Checking...
              </span>
            ) : latestUpdate ? (
              <span className="flex flex-wrap items-center gap-x-1.5 gap-y-0.5 tabular-nums">
                <span className="font-semibold text-emerald-300">
                  {formatVersionLabel(
                    latestUpdate.tag_name,
                    latestUpdate.name,
                    latestUpdate.build_number
                  )}
                </span>
                {formatReleaseSize(latestUpdate.asset_size_bytes) && (
                  <span className="text-zinc-400">
                    ({formatReleaseSize(latestUpdate.asset_size_bytes)})
                  </span>
                )}
                {formatReleaseDate(latestUpdate.published_at) && (
                  <>
                    <span className="text-zinc-600" aria-hidden="true">·</span>
                    <span className="text-zinc-400">{formatReleaseDate(latestUpdate.published_at)}</span>
                  </>
                )}
                <span className="text-zinc-600" aria-hidden="true">·</span>
                <span className="text-zinc-400">Installed: {currentLabel}</span>
                {latestUpdate.notes && (
                  <>
                    <span className="text-zinc-600" aria-hidden="true">·</span>
                    <button
                      type="button"
                      onClick={() => setShowReleaseNotes((v) => !v)}
                      className="text-indigo-300 hover:text-indigo-200 font-medium"
                    >
                      {showReleaseNotes ? "Hide notes" : "What\u2019s new"}
                    </button>
                  </>
                )}
              </span>
            ) : (
              <span className="flex flex-wrap items-center gap-x-1.5 gap-y-0.5 text-zinc-400 tabular-nums">
                <span className="inline-flex items-center gap-1 text-emerald-300 font-medium">
                  <CheckCircle2 className="w-3.5 h-3.5" />
                  Up to date
                </span>
                <span className="text-zinc-600" aria-hidden="true">·</span>
                <span className="text-zinc-200">{currentLabel}</span>
                {checkedTimeLabel && (
                  <>
                    <span className="text-zinc-600" aria-hidden="true">·</span>
                    <span className="text-zinc-500">{checkedTimeLabel}</span>
                  </>
                )}
              </span>
            )}
          </div>

          <div className="flex items-center gap-1.5 shrink-0">
            <button
              type="button"
              onClick={() => {
                setShowRollbackHistory((v) => !v);
                setConfirmRollbackTag(null);
              }}
              className="inline-flex items-center gap-1 px-2 py-1 rounded-md text-[11px] font-medium text-zinc-400 hover:text-zinc-100 hover:bg-white/5 transition-colors"
              title="Roll back up to 2 previous builds"
            >
              {showRollbackHistory ? (
                <ChevronDown className="w-3 h-3" />
              ) : (
                <ChevronRight className="w-3 h-3" />
              )}
              <span>
                Rollback{rollbackReleases.length > 0 ? ` (${rollbackReleases.length})` : ""}
              </span>
            </button>

            <a
              href={platformReleasesUrl}
              target="_blank"
              rel="noopener noreferrer"
              onClick={handleOpenPlatformReleases}
              className="inline-flex items-center gap-1 px-2 py-1 rounded-md text-[11px] font-medium text-indigo-400 hover:text-indigo-300 hover:bg-white/5 transition-colors whitespace-nowrap"
              title={
                IS_LINUX
                  ? "View latest Linux release on GitHub"
                  : "View latest Windows release on GitHub"
              }
            >
              <span>Releases</span>
              <ExternalLink className="w-3 h-3" />
            </a>

            {latestUpdate ? (
              <>
                <button
                  type="button"
                  disabled={installingTag !== null}
                  onClick={() => installVersion(latestUpdate)}
                  className="inline-flex items-center gap-1.5 px-3 py-1 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-xs font-bold text-white transition-colors whitespace-nowrap disabled:opacity-50"
                >
                  <Download className="w-3.5 h-3.5" />
                  {installingTag === latestUpdate.tag_name ? "Downloading..." : "Update & Restart"}
                </button>
                <button
                  type="button"
                  disabled={checkingUpdates || installingTag !== null}
                  onClick={() => checkForUpdates()}
                  title="Check for updates"
                  aria-label="Check for updates"
                  className="p-1.5 rounded-lg bg-[#252a34] hover:bg-[#303643] border border-white/10 text-zinc-300 transition-colors disabled:opacity-50"
                >
                  <RefreshCw className={`w-3.5 h-3.5 ${checkingUpdates ? "animate-spin text-indigo-400" : ""}`} />
                </button>
              </>
            ) : (
              <button
                type="button"
                disabled={checkingUpdates || installingTag !== null}
                onClick={() => checkForUpdates()}
                className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg bg-[#252a34] hover:bg-[#303643] border border-white/10 text-xs font-semibold text-zinc-200 transition-colors whitespace-nowrap disabled:opacity-50"
              >
                <RefreshCw className={`w-3 h-3 text-indigo-400 ${checkingUpdates ? "animate-spin" : ""}`} />
                {checkingUpdates ? "Checking..." : "Check"}
              </button>
            )}
          </div>
        </div>

        {latestUpdate && showReleaseNotes && latestUpdate.notes && (
          <div className="pt-2 border-t border-white/10 text-xs text-zinc-300 whitespace-pre-line leading-relaxed">
            {latestUpdate.notes}
          </div>
        )}

        {updateStatusMsg && (
          <div
            className={`px-3 py-1.5 rounded-lg border text-xs flex items-center gap-2 ${
              updateStatusMsg.ok
                ? "bg-emerald-500/10 border-emerald-500/25 text-emerald-200"
                : "bg-rose-500/10 border-rose-500/25 text-rose-200"
            }`}
          >
            {updateStatusMsg.ok ? (
              <CheckCircle2 className="w-3.5 h-3.5 flex-shrink-0" />
            ) : (
              <AlertTriangle className="w-3.5 h-3.5 flex-shrink-0" />
            )}
            <span>{updateStatusMsg.text}</span>
          </div>
        )}

        {showRollbackHistory && (
          <div className="pt-2 border-t border-white/10 space-y-1.5">
            {rollbackReleases.length === 0 ? (
              <div className="text-xs text-zinc-500 py-0.5">
                No earlier builds available for quick rollback right now.
              </div>
            ) : (
              <div className="divide-y divide-white/5">
                {rollbackReleases.map((rel) => {
                  const isBusy = installingTag === rel.tag_name;
                  const isConfirming = confirmRollbackTag === rel.tag_name;
                  const label = formatVersionLabel(rel.tag_name, rel.name, rel.build_number);
                  const dateLabel = formatReleaseDate(rel.published_at);
                  const sizeLabel = formatReleaseSize(rel.asset_size_bytes);

                  return (
                    <div
                      key={rel.tag_name}
                      className="py-1.5 first:pt-0 last:pb-0 flex items-center justify-between gap-3 text-xs"
                    >
                      <div className="min-w-0 flex flex-wrap items-center gap-x-2 tabular-nums">
                        <span className="font-medium text-zinc-200">{label}</span>
                        {dateLabel && (
                          <>
                            <span className="text-zinc-600" aria-hidden="true">·</span>
                            <span className="text-zinc-500">{dateLabel}</span>
                          </>
                        )}
                        {sizeLabel && (
                          <>
                            <span className="text-zinc-600" aria-hidden="true">·</span>
                            <span className="text-zinc-500">{sizeLabel}</span>
                          </>
                        )}
                      </div>

                      <div className="flex items-center gap-1.5 shrink-0">
                        {isConfirming ? (
                          <>
                            <button
                              type="button"
                              disabled={installingTag !== null}
                              onClick={() => installVersion(rel)}
                              className="px-2 py-0.5 rounded bg-amber-600 hover:bg-amber-500 text-xs font-semibold text-white transition-colors disabled:opacity-50"
                            >
                              {isBusy ? "Installing..." : "Confirm"}
                            </button>
                            <button
                              type="button"
                              onClick={() => setConfirmRollbackTag(null)}
                              className="px-2 py-0.5 rounded text-xs text-zinc-400 hover:text-zinc-200"
                            >
                              Cancel
                            </button>
                          </>
                        ) : (
                          <button
                            type="button"
                            disabled={installingTag !== null}
                            onClick={() => setConfirmRollbackTag(rel.tag_name)}
                            className="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-white/5 hover:bg-white/10 border border-white/10 text-xs font-medium text-zinc-300 hover:text-zinc-100 disabled:opacity-50"
                          >
                            <RotateCcw className="w-3 h-3 text-zinc-400" />
                            {isBusy ? "Rolling back..." : "Roll back"}
                          </button>
                        )}
                      </div>
                    </div>
                  );
                })}
              </div>
            )}
            <div className="text-[11px] text-zinc-500">
              {archivedOlderCount > 0
                ? `${archivedOlderCount} older ${archivedOlderCount === 1 ? "release" : "releases"} on `
                : "Older builds on "}
              <a
                href={allReleasesUrl}
                target="_blank"
                rel="noopener noreferrer"
                onClick={handleOpenAllReleases}
                className="text-indigo-400 hover:text-indigo-300 underline underline-offset-2"
              >
                GitHub Releases
              </a>
              .
            </div>
          </div>
        )}
      </div>

      {/* CORE SETTINGS — COMPACT 2-COLUMN GRID */}
      <div className="grid grid-cols-1 lg:grid-cols-2 gap-3">
        {/* CARD 1: SYSTEM TRAY & STARTUP */}
        <div className="bg-[#1e222b] border border-white/10 rounded-xl p-3.5 space-y-2.5">
          <div className="flex items-center gap-2 text-[11px] font-bold uppercase tracking-wider text-indigo-300">
            <Minimize2 className="w-3.5 h-3.5" />
            System Tray &amp; Startup
          </div>

          <div className="divide-y divide-white/5">
            <SettingRow
              title="Close (✕) sends to System Tray"
              hint="Keeps AI Mic & Overlays running in tray (Right-Click Tray → Quit to exit)."
              checked={cfg.close_to_tray}
              onChange={(v) => pushCfg({ ...cfg, close_to_tray: v })}
            />
            <SettingRow
              title="Minimize (—) hides to System Tray"
              hint={
                IS_LINUX
                  ? "Tucks app to tray when minimized (Wayland compositors may keep taskbar entry)."
                  : "Tucks app off Taskbar when minimized; click tray icon to restore."
              }
              checked={cfg.minimize_to_tray}
              onChange={(v) => pushCfg({ ...cfg, minimize_to_tray: v })}
            />
            <SettingRow
              title="Always hide from Taskbar"
              hint={
                IS_LINUX
                  ? "Pure tray utility mode (supported on X11; ignored by Wayland compositors)."
                  : "Pure tray utility mode even while window is open."
              }
              checked={cfg.always_hide_from_taskbar}
              onChange={(v) => pushCfg({ ...cfg, always_hide_from_taskbar: v })}
            />
            <SettingRow
              title="Start minimized in System Tray"
              hint="Launches silently into tray with zero popup window."
              checked={cfg.start_minimized_to_tray}
              onChange={(v) => pushCfg({ ...cfg, start_minimized_to_tray: v })}
            />
            <SettingRow
              icon={<Power className="w-3.5 h-3.5 text-emerald-400" />}
              title={IS_LINUX ? "Launch automatically at login" : "Launch automatically with Windows"}
              hint={
                IS_LINUX
                  ? "Writes XDG autostart entry (~/.config/autostart/streamer-kit.desktop)."
                  : "Registers StreamerKit.exe at boot (CurrentVersion\\Run)."
              }
              checked={cfg.launch_at_startup}
              onChange={(v) => pushCfg({ ...cfg, launch_at_startup: v })}
            />
          </div>
        </div>

        {/* CARD 2: STREAMER MODE & DISCORD AUTO-SYNC */}
        <div className="bg-[#1e222b] border border-indigo-500/30 rounded-xl p-3.5 space-y-2.5 flex flex-col justify-between">
          <div className="space-y-2.5">
            <div className="flex flex-wrap items-center justify-between gap-1.5">
              <div className="flex items-center gap-1.5 text-[11px] font-bold uppercase tracking-wider text-indigo-300">
                {streamerStatus?.active ? (
                  <ShieldCheck className="w-3.5 h-3.5 text-cyan-300" />
                ) : (
                  <Shield className="w-3.5 h-3.5" />
                )}
                {"Streamer Mode & Discord (Alt+S)"}
              </div>
              <div className="flex items-center gap-1.5">
                <span
                  className={`px-1.5 py-0.5 rounded text-[10px] font-semibold border ${
                    streamerStatus?.discord_running
                      ? "bg-emerald-500/15 border-emerald-400/35 text-emerald-300"
                      : "bg-zinc-800 border-white/10 text-zinc-400"
                  }`}
                >
                  {streamerStatus?.discord_running ? "Discord Live" : "Discord Off"}
                </span>
                {streamerStatus?.broadcast_app_running && (
                  <span className="px-1.5 py-0.5 rounded text-[10px] font-semibold bg-cyan-500/15 border border-cyan-400/35 text-cyan-300">
                    OBS / Meld
                  </span>
                )}
              </div>
            </div>

            <div className="divide-y divide-white/5">
              <SettingRow
                title="Sync Discord Streamer Mode"
                hint={
                  IS_LINUX
                    ? "Toggles Streamer Mode via Alt+S (customizable in Desktop Global Shortcuts) or the system tray."
                    : "Toggles Discord Streamer Mode via linked keybind when pressing Alt+S."
                }
                checked={cfg.streamer_mode_discord_sync ?? true}
                onChange={(v) => pushCfg({ ...cfg, streamer_mode_discord_sync: v })}
              />
              <SettingRow
                title="Auto-enable on Meld Studio or OBS"
                hint="Turns Streamer Mode ON/OFF automatically with your broadcast app."
                checked={cfg.streamer_mode_auto_detect_obs_meld ?? false}
                onChange={(v) => pushCfg({ ...cfg, streamer_mode_auto_detect_obs_meld: v })}
              />
              <SettingRow
                title="Ensure AI Mic & Ghost HUD protection"
                hint="Starts AI Mic Filter and capture-hides Ghost HUD on Streamer Mode."
                checked={cfg.streamer_mode_ensure_mic ?? true}
                onChange={(v) => pushCfg({ ...cfg, streamer_mode_ensure_mic: v })}
              />
            </div>
          </div>

          <div className="bg-[#151820] border border-white/10 rounded-lg p-2.5 space-y-2">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-1.5 text-[11px] font-semibold text-zinc-300">
                <Keyboard className="w-3.5 h-3.5 text-indigo-400" />
                Discord Keybind
              </div>
              <select
                value={cfg.streamer_mode_discord_hotkey || "Ctrl+Shift+Alt+F9"}
                onChange={(e) =>
                  pushCfg({ ...cfg, streamer_mode_discord_hotkey: e.target.value })
                }
                className="bg-[#1e222b] border border-white/15 rounded-md px-2 py-1 text-[11px] font-mono font-semibold text-zinc-100 focus:outline-none focus:border-indigo-400"
              >
                {DISCORD_HOTKEY_OPTIONS.map((opt) => (
                  <option key={opt} value={opt}>
                    {opt}
                  </option>
                ))}
              </select>
            </div>

            <div className="flex flex-wrap items-center justify-between gap-1.5">
              <div className="flex flex-wrap items-center gap-1.5">
                <button
                  type="button"
                  disabled={autoFillCountdown !== null}
                  onClick={() => handleSendDiscordKeybind(3)}
                  className="inline-flex items-center gap-1 px-2.5 py-1 rounded-md bg-indigo-600 hover:bg-indigo-500 text-[11px] font-bold text-white disabled:opacity-60"
                >
                  <Keyboard className="w-3 h-3" />
                  {autoFillCountdown !== null
                    ? autoFillCountdown > 0
                      ? `Click Discord (${autoFillCountdown}s)...`
                      : "Sending..."
                    : "Auto-Fill (3s)"}
                </button>
                <button
                  type="button"
                  disabled={autoFillCountdown !== null}
                  onClick={() => handleSendDiscordKeybind(0)}
                  className="px-2.5 py-1 rounded-md bg-[#252a34] hover:bg-[#303643] border border-white/10 text-[11px] font-semibold text-zinc-200 disabled:opacity-50"
                >
                  Test / Resync
                </button>
              </div>
              <button
                type="button"
                onClick={() => setShowDiscordGuide((v) => !v)}
                className="inline-flex items-center gap-0.5 text-[11px] text-indigo-300 hover:text-indigo-200 font-medium"
              >
                {showDiscordGuide ? <ChevronDown className="w-3 h-3" /> : <ChevronRight className="w-3 h-3" />}
                10s Setup
              </button>
            </div>

            {showDiscordGuide && (
              <div className="text-[11px] text-zinc-400 leading-relaxed pt-1 border-t border-white/5">
                Open <span className="text-zinc-200 font-medium">Discord → User Settings → Keybinds → Add a Keybind</span>, set Action to{" "}
                <span className="text-emerald-300 font-medium">Toggle Streamer Mode</span>, click{" "}
                <span className="text-zinc-200 font-medium">Record Keybind</span>, then click{" "}
                <span className="text-zinc-200 font-medium">Auto-Fill (3s)</span> (or press{" "}
                <span className="font-mono text-zinc-200">
                  {cfg.streamer_mode_discord_hotkey || "Ctrl+Shift+Alt+F9"}
                </span>
                ).
              </div>
            )}

            {discordHelperMsg && (
              <div
                className={`text-[11px] font-medium ${
                  discordHelperMsg.ok ? "text-emerald-300" : "text-rose-300"
                }`}
              >
                {discordHelperMsg.text}
              </div>
            )}
          </div>
        </div>

        {/* CARD 3: PHYSICAL MIC 80% VOLUME GUARD */}
        <div className="bg-[#1e222b] border border-indigo-500/25 rounded-xl p-3.5 space-y-2.5">
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-1.5 text-[11px] font-bold uppercase tracking-wider text-cyan-300">
              <Mic className="w-3.5 h-3.5" />
              Physical Mic Volume Guard (80%)
            </div>
            <button
              type="button"
              onClick={() => applyHwVolume(80, true)}
              className="flex items-center gap-1 px-2.5 py-1 rounded-md bg-emerald-600 hover:bg-emerald-500 text-[11px] font-bold text-white shadow"
            >
              <Lock className="w-3 h-3" />
              Lock 80%
            </button>
          </div>

          <div className="bg-[#151820] border border-white/10 rounded-lg p-2.5 space-y-2">
            <div className="flex items-center justify-between gap-2 text-xs">
              <div className="flex items-center gap-1.5 min-w-0">
                <span className="font-semibold text-zinc-100 truncate">
                  {hwMic?.device_name ?? "Detecting physical mic..."}
                </span>
                {hwMic?.is_windows_default && (
                  <span className="px-1.5 py-0.5 rounded bg-emerald-500/15 border border-emerald-500/30 text-[10px] font-semibold text-emerald-300 shrink-0">
                    Default
                  </span>
                )}
              </div>
              <span
                className={`font-mono font-bold text-xs shrink-0 ${
                  hwMic?.volume_pct === 80 ? "text-emerald-400" : "text-amber-300"
                }`}
                title="Live Windows recording level (never touches CABLE Output)"
              >
                Live {hwMic?.volume_pct ?? cfg.hw_mic_target_pct}%
              </span>
            </div>

            <div className="flex items-center gap-2.5">
              <span className="text-[11px] text-zinc-400 shrink-0">Target</span>
              <input
                type="range"
                min={10}
                max={100}
                step={1}
                value={cfg.hw_mic_target_pct}
                onChange={(e) => scheduleHwVolume(parseInt(e.target.value, 10))}
                onPointerUp={flushHwVolume}
                onKeyUp={flushHwVolume}
                className="flex-1 accent-[#5b6ef5]"
              />
              <span className="text-xs font-mono font-bold text-zinc-100 w-9 text-right tabular-nums">
                {cfg.hw_mic_target_pct}%
              </span>
            </div>
          </div>

          <SettingRow
            title="Auto-Lock Physical Mic Volume"
            hint={`Restores ${cfg.hw_mic_target_pct}% every 2s if Discord, games, or browsers boost your mic.`}
            checked={cfg.lock_hw_mic_volume}
            onChange={(v) => pushCfg({ ...cfg, lock_hw_mic_volume: v })}
          />
        </div>

        {/* CARD 4: AUDIO LATENCY & RECOVERY */}
        <div className="bg-[#1e222b] border border-white/10 rounded-xl p-3.5 space-y-2.5 flex flex-col justify-between">
          <div className="space-y-2">
            <div className="flex items-center gap-1.5 text-[11px] font-bold uppercase tracking-wider text-amber-300">
              <Zap className="w-3.5 h-3.5" />
              Audio Latency &amp; Recovery
            </div>

            <div className="divide-y divide-white/5">
              <SettingRow
                icon={<Zap className="w-3.5 h-3.5 text-amber-400" />}
                title={IS_LINUX ? "Ultra-Low Latency PipeWire Buffer" : "Ultra-Low Latency WASAPI Buffer"}
                hint="Tight adaptive cushion with Silence-Snap; disable for extra headroom under heavy load."
                checked={cfg.ultra_low_latency}
                onChange={(v) => pushCfg({ ...cfg, ultra_low_latency: v })}
              />
              <SettingRow
                icon={<RefreshCw className="w-3.5 h-3.5 text-cyan-400" />}
                title="USB Unplug Hardware Auto-Reconnect"
                hint={
                  IS_LINUX
                    ? "Reconnects automatically if PipeWire/PulseAudio reports your USB mic unplugged."
                    : "Reconnects only if Windows reports your physical USB mic unplugged."
                }
                checked={cfg.auto_recover_audio ?? false}
                onChange={(v) => pushCfg({ ...cfg, auto_recover_audio: v })}
              />

              {IS_LINUX && (
                <>
                  <SettingRow
                    icon={<Volume2 className="w-3.5 h-3.5 text-emerald-400" />}
                    title="FPS-Safe Output Volume Boost"
                    hint="Clean PipeWire float gain (0 ms latency, untouched directional imaging; auto-resets to 100% on exit)."
                    checked={cfg.linux_output_boost_enabled ?? false}
                    onChange={(v) => pushCfg({ ...cfg, linux_output_boost_enabled: v })}
                  />
                  <div className="flex items-center gap-2.5 py-1.5">
                    <span className="text-[11px] text-zinc-400 shrink-0">Boost gain</span>
                    <input
                      type="range"
                      min={100}
                      max={130}
                      step={5}
                      value={cfg.linux_output_boost_pct ?? 115}
                      disabled={!cfg.linux_output_boost_enabled}
                      onChange={(e) =>
                        pushCfg({ ...cfg, linux_output_boost_pct: parseInt(e.target.value, 10) })
                      }
                      className="flex-1 accent-[#5b6ef5] disabled:opacity-50"
                    />
                    <span className="text-xs font-mono font-bold text-zinc-100 w-11 text-right tabular-nums">
                      {cfg.linux_output_boost_pct ?? 115}%
                    </span>
                  </div>
                  <div className="flex flex-wrap items-center justify-between gap-2 py-1.5">
                    <div className="text-[11px] min-w-0 truncate">
                      {ampMsg ? (
                        <span className={ampMsg.ok ? "text-emerald-300" : "text-rose-300"}>
                          {ampMsg.text}
                        </span>
                      ) : (
                        <span className="text-zinc-500">
                          Quiet output? Raise your hardware amp to 0 dB.
                        </span>
                      )}
                    </div>
                    <button
                      type="button"
                      disabled={unlockingAmp}
                      onClick={handleUnlockAmp}
                      className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-md bg-[#252a34] hover:bg-[#303643] border border-white/10 text-[11px] font-semibold text-zinc-200 shrink-0 disabled:opacity-50"
                    >
                      <Unlock className={`w-3 h-3 text-emerald-400 ${unlockingAmp ? "animate-pulse" : ""}`} />
                      {unlockingAmp ? "Unlocking..." : "Unlock Hardware Amp (0 dB)"}
                    </button>
                  </div>
                </>
              )}
            </div>
          </div>

          <div className="space-y-2 pt-1 border-t border-white/5">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="text-[11px] min-w-0 truncate">
                {resyncMsg ? (
                  <span className={resyncMsg.ok ? "text-emerald-300" : "text-rose-300"}>
                    {resyncMsg.text}
                  </span>
                ) : (
                  <span className="text-zinc-500">Glitch after waking PC or swapping headsets?</span>
                )}
              </div>
              <button
                type="button"
                disabled={resyncingAudio}
                onClick={handleResyncAudio}
                className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-md bg-[#252a34] hover:bg-[#303643] border border-white/10 text-[11px] font-semibold text-zinc-200 shrink-0 disabled:opacity-50"
              >
                <RefreshCw className={`w-3 h-3 text-cyan-400 ${resyncingAudio ? "animate-spin" : ""}`} />
                {resyncingAudio ? "Resyncing..." : "Resync Audio"}
              </button>
            </div>

            <div className="bg-[#151820] border border-white/5 rounded-lg px-2.5 py-1.5 text-[11px] text-zinc-400">
              <button
                type="button"
                onClick={() => setShowVbCableTip((v) => !v)}
                className="w-full flex items-center justify-between gap-2 text-left text-zinc-300 hover:text-white"
              >
                <span className="inline-flex items-center gap-1 font-medium">
                  {showVbCableTip ? <ChevronDown className="w-3 h-3" /> : <ChevronRight className="w-3 h-3" />}
                  {IS_LINUX
                    ? "Linux PipeWire Tip (Low System Volume / Pro Audio)"
                    : "VB-CABLE Pro Tip (cut factory 149 ms buffer)"}
                </span>
                <ExternalLink className="w-3 h-3 text-zinc-500 flex-shrink-0" />
              </button>
              {showVbCableTip && (
                <div className="pt-1.5 mt-1.5 border-t border-white/5 text-zinc-400 leading-relaxed">
                  {IS_LINUX ? (
                    <>
                      If all desktop audio sounds quiet, switch your headphones/speakers in{" "}
                      <strong className="text-zinc-200">System Settings → Sound</strong> from{" "}
                      <span className="font-mono text-zinc-300">Pro Audio</span> to{" "}
                      <strong className="text-emerald-300">Analog Stereo Duplex</strong> (or raise
                      hardware Headphone/Master gain in{" "}
                      <span className="font-mono text-zinc-300">alsamixer</span>).
                    </>
                  ) : (
                    <>
                      Run{" "}
                      <span className="font-mono text-zinc-300">
                        C:\Program Files\VB\CABLE\VBCABLE_ControlPanel.exe
                      </span>{" "}
                      as Administrator → Options → Max Latency →{" "}
                      <strong className="text-emerald-300">1024 smp</strong>.
                    </>
                  )}
                </div>
              )}
            </div>
          </div>
        </div>
      </div>

      {/* BACKUP & CLOUD FOLDER SYNC — COMPACT FULL-WIDTH BAR */}
      <div className="bg-[#1e222b] border border-emerald-500/25 rounded-xl p-3.5 space-y-2.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <HardDrive className="w-3.5 h-3.5 text-emerald-300" />
            <span className="text-[11px] font-bold uppercase tracking-wider text-emerald-300">
              Backup &amp; Cloud Folder Sync (.json)
            </span>
          </div>
          <div className="flex items-center gap-1.5">
            <button
              type="button"
              disabled={backupBusy}
              onClick={handleDownloadBackup}
              className="inline-flex items-center gap-1 px-2.5 py-1 rounded-md bg-emerald-600 hover:bg-emerald-500 text-[11px] font-bold text-white disabled:opacity-50"
            >
              <Download className="w-3 h-3" />
              Export .json
            </button>
            <button
              type="button"
              disabled={backupBusy}
              onClick={() => restoreInputRef.current?.click()}
              className="inline-flex items-center gap-1 px-2.5 py-1 rounded-md bg-[#252a34] hover:bg-[#303643] border border-white/10 text-[11px] font-semibold text-zinc-200 disabled:opacity-50"
            >
              <Upload className="w-3 h-3 text-indigo-400" />
              Restore .json
            </button>
            <input
              ref={restoreInputRef}
              type="file"
              accept=".json,application/json"
              className="hidden"
              onChange={(e) => void handleRestoreBackupFile(e.target.files?.[0] ?? null)}
            />
          </div>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <div className="flex items-center gap-1.5 flex-1 min-w-[240px] bg-[#151820] border border-white/10 rounded-lg px-2.5 py-1">
            <FolderSync className="w-3.5 h-3.5 text-emerald-400 flex-shrink-0" />
            <input
              type="text"
              value={backupFolderInput}
              onChange={(e) => setBackupFolderInput(e.target.value)}
              placeholder="Google Drive / OneDrive folder (e.g. G:\My Drive\StreamerKit)"
              className="w-full bg-transparent text-xs font-mono text-zinc-100 placeholder:text-zinc-500 focus:outline-none"
            />
          </div>
          <button
            type="button"
            disabled={backupBusy}
            onClick={() => void handleSaveBackupFolder(false)}
            className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg bg-[#252a34] hover:bg-[#303643] border border-white/10 text-xs font-semibold text-zinc-200 disabled:opacity-50"
          >
            <Save className="w-3 h-3 text-indigo-400" />
            Save
          </button>
          <button
            type="button"
            disabled={backupBusy || !backupFolderInput.trim()}
            onClick={() => void handleSaveBackupFolder(true)}
            className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg bg-indigo-600 hover:bg-indigo-500 text-xs font-bold text-white disabled:opacity-50"
          >
            <FolderSync className="w-3 h-3" />
            Write Now
          </button>
        </div>

        <div className="flex flex-wrap items-center justify-between gap-2 text-[11px] text-zinc-500">
          <span>
            Auto-writes <span className="font-mono text-zinc-300">streamer-kit-backup.json</span> on clean exit (Mic presets, Audio Router, Chat, Music &amp; Settings).
          </span>
        </div>

        {backupMsg && (
          <div
            className={`px-3 py-1.5 rounded-lg border text-xs flex items-center gap-2 ${
              backupMsg.ok
                ? "bg-emerald-500/10 border-emerald-500/25 text-emerald-200"
                : "bg-rose-500/10 border-rose-500/25 text-rose-200"
            }`}
          >
            {backupMsg.ok ? (
              <CheckCircle2 className="w-3.5 h-3.5 flex-shrink-0" />
            ) : (
              <AlertTriangle className="w-3.5 h-3.5 flex-shrink-0" />
            )}
            <span className="break-all">{backupMsg.text}</span>
          </div>
        )}
      </div>
    </div>
  );
}
