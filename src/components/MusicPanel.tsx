import { useEffect, useRef, useState } from "react";
import {
  isInteractiveRuntime,
  isTauriRuntime,
  safeInvoke as invoke,
  safeListen as listen,
} from "../utils/tauriBridge";
import { Music, Copy, Check, Disc3, EyeOff, Sliders, Sparkles, Play, Pause, SkipForward } from "lucide-react";
import type { MediaConfig, NowPlayingInfo } from "../types";

const SAFE_THUMBNAIL_RE = /^data:image\/(?:png|jpeg|jpg|webp|gif|bmp);base64,[A-Za-z0-9+/=]+$/i;

function fmtTime(sec: number) {
  if (!Number.isFinite(sec)) return "0:00";
  const s = Math.max(0, Math.floor(sec));
  const m = Math.floor(s / 60);
  const r = s % 60;
  return `${m}:${r.toString().padStart(2, "0")}`;
}

const DEFAULT_MEDIA_CFG: MediaConfig = {
  filter_mode: "all",
  theme: "glass",
  hide_when_paused: false,
  show_progress: true,
  show_platform_badge: true,
};

export default function MusicPanel() {
  const [info, setInfo] = useState<NowPlayingInfo>({
    title: "Nothing Playing",
    artist: "Play Spotify or YouTube Music",
    album: "",
    source_app: "",
    platform: "other",
    is_playing: false,
    position_secs: 0,
    duration_secs: 0,
  });
  const [cfg, setCfg] = useState<MediaConfig>(DEFAULT_MEDIA_CFG);
  const [livePos, setLivePos] = useState(0);
  const [obsUrl, setObsUrl] = useState("http://127.0.0.1:17890/overlay/now-playing");
  const [copied, setCopied] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const copyTimerRef = useRef<number | null>(null);
  const cfgRef = useRef<MediaConfig>(DEFAULT_MEDIA_CFG);

  const inDesktopRuntime = isTauriRuntime();
  const canRunRuntime = isInteractiveRuntime();

  useEffect(() => {
    cfgRef.current = cfg;
  }, [cfg]);

  useEffect(() => {
    if (!canRunRuntime) return;
    let cancelled = false;
    invoke<NowPlayingInfo>("get_now_playing")
      .then((res) => {
        if (!cancelled) {
          setInfo(res);
          setLivePos(res.position_secs || 0);
        }
      })
      .catch(() => {});
    invoke<MediaConfig>("get_media_config")
      .then((c) => {
        if (!cancelled) {
          cfgRef.current = c;
          setCfg(c);
        }
      })
      .catch(() => {});
    invoke<[string, string]>("get_overlay_urls")
      .then(([, mediaUrl]) => {
        if (!cancelled) setObsUrl(mediaUrl);
      })
      .catch(() => {});

    const unlistenMedia = listen<NowPlayingInfo>("media-update", (ev) => {
      if (!cancelled) {
        setInfo(ev.payload);
        setLivePos(ev.payload.position_secs || 0);
      }
    });
    const unlistenCfg = listen<MediaConfig>("media-config-updated", (ev) => {
      if (!cancelled) {
        cfgRef.current = ev.payload;
        setCfg(ev.payload);
      }
    });

    return () => {
      cancelled = true;
      unlistenMedia.then((f) => f()).catch(() => {});
      unlistenCfg.then((f) => f()).catch(() => {});
      if (copyTimerRef.current !== null) {
        clearTimeout(copyTimerRef.current);
        copyTimerRef.current = null;
      }
    };
  }, [canRunRuntime]);

  // Smooth 1s client-side progress tick between GSMTC updates
  useEffect(() => {
    if (!info.is_playing || !Number.isFinite(info.duration_secs) || info.duration_secs <= 0) return;
    const t = setInterval(() => {
      setLivePos((p) => {
        const safeP = Number.isFinite(p) ? p : 0;
        return Math.min(info.duration_secs, safeP + 1);
      });
    }, 1000);
    return () => clearInterval(t);
  }, [info.is_playing, info.duration_secs, info.title]);

  const patchCfg = async (partial: Partial<MediaConfig>) => {
    const prev = cfgRef.current;
    const next = { ...prev, ...partial };
    cfgRef.current = next;
    setCfg(next);
    setErrorMsg(null);
    try {
      const saved = await invoke<MediaConfig>("update_media_config", { config: next });
      cfgRef.current = saved;
      setCfg(saved);
    } catch (err) {
      cfgRef.current = prev;
      setCfg(prev);
      setErrorMsg(err instanceof Error ? err.message : String(err));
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

  const safeDuration = Number.isFinite(info.duration_secs) && info.duration_secs > 0 ? info.duration_secs : 0;
  const safeLivePos = Number.isFinite(livePos) && livePos > 0 ? livePos : 0;
  const pct = safeDuration > 0 ? Math.min(100, (safeLivePos / safeDuration) * 100) : 0;
  const safeThumbnailUrl =
    info.thumbnail_data_url && SAFE_THUMBNAIL_RE.test(info.thumbnail_data_url)
      ? info.thumbnail_data_url
      : null;

  const isPill = cfg.theme === "pill";
  const isVinyl = cfg.theme === "vinyl";
  const isHiddenIdle = cfg.hide_when_paused && !info.is_playing;

  const barGradient =
    info.platform === "spotify"
      ? "from-[#1db954] to-emerald-400"
      : info.platform === "ytmusic"
      ? "from-red-600 to-rose-400"
      : "from-indigo-500 to-cyan-400";

  return (
    <div className="space-y-5">
      {/* Header + Source Filter */}
      <div className="bg-surface-800 border border-white/10 rounded-2xl p-5 flex flex-wrap items-center justify-between gap-4">
        <div className="flex items-center gap-3">
          <div className="p-3 rounded-xl bg-emerald-500/15 text-emerald-400 border border-emerald-500/25">
            <Music className="w-6 h-6" />
          </div>
          <div>
            <h2 className="text-lg font-bold">Spotify & YouTube Music Stream Overlay</h2>
            <p className="text-xs text-zinc-400">
              {typeof navigator !== "undefined" && /linux/i.test(navigator.userAgent)
                ? "Native Linux MPRIS D-Bus capture — zero API keys or browser extensions required"
                : "Native Windows GSMTC capture — zero API keys or browser extensions required"}
            </p>
          </div>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          {!inDesktopRuntime && (
            <>
              <button
                type="button"
                onClick={() => invoke<NowPlayingInfo>("web_toggle_now_playing").catch(() => {})}
                className="inline-flex items-center gap-1.5 px-3 py-2 rounded-lg bg-surface-900 hover:bg-surface-700 border border-white/10 text-xs font-semibold text-zinc-200 transition"
              >
                {info.is_playing ? <Pause className="w-3.5 h-3.5 text-emerald-400" /> : <Play className="w-3.5 h-3.5 text-emerald-400" />}
                {info.is_playing ? "Pause Track" : "Play Track"}
              </button>
              <button
                type="button"
                onClick={() => invoke<NowPlayingInfo>("web_next_demo_track").catch(() => {})}
                className="inline-flex items-center gap-1.5 px-3 py-2 rounded-lg bg-surface-900 hover:bg-surface-700 border border-white/10 text-xs font-semibold text-zinc-200 transition"
              >
                <SkipForward className="w-3.5 h-3.5 text-indigo-400" /> Next Track
              </button>
            </>
          )}
          <select
            aria-label="Media source filter"
            value={cfg.filter_mode}
            onChange={(e) => void patchCfg({ filter_mode: e.target.value })}
            className="bg-surface-900 border border-white/10 rounded-lg px-3 py-2 text-xs text-zinc-200"
          >
            <option value="all">Source: All Media Players</option>
            <option value="music_only">Source: Spotify + YouTube Music</option>
            <option value="spotify">Source: Spotify Only</option>
            <option value="ytmusic">Source: YouTube Music / Browser Only</option>
          </select>
        </div>
      </div>

      {errorMsg && (
        <div className="px-4 py-2.5 rounded-xl bg-red-500/10 border border-red-500/30 text-xs text-red-200">
          Failed to save media widget settings: {errorMsg}
        </div>
      )}

      {/* Widget Customization Controls */}
      <div className="bg-surface-800 border border-white/10 rounded-2xl p-5 space-y-4">
        <div className="flex items-center gap-2 text-xs font-bold tracking-wider uppercase text-zinc-300">
          <Sliders className="w-4 h-4 text-indigo-400" /> Meld Studio / OBS Widget Style
        </div>

        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex gap-1.5 bg-surface-900 p-1 rounded-xl border border-white/10">
            {[
              { id: "glass", label: "Glass Card" },
              { id: "pill", label: "Compact Pill" },
              { id: "vinyl", label: "Spinning Vinyl" },
            ].map((t) => (
              <button
                key={t.id}
                type="button"
                onClick={() => patchCfg({ theme: t.id })}
                className={`px-3.5 py-1.5 rounded-lg text-xs font-semibold transition ${
                  cfg.theme === t.id
                    ? "bg-indigo-600 text-white"
                    : "text-zinc-400 hover:text-zinc-200"
                }`}
              >
                {t.label}
              </button>
            ))}
          </div>

          <div className="flex flex-wrap items-center gap-4 text-xs text-zinc-300">
            <label className="flex items-center gap-2 cursor-pointer">
              <input
                type="checkbox"
                checked={cfg.hide_when_paused}
                onChange={(e) => patchCfg({ hide_when_paused: e.target.checked })}
                className="w-4 h-4 accent-emerald-500 rounded"
              />
              <span className="flex items-center gap-1">
                <EyeOff className="w-3.5 h-3.5 text-zinc-400" /> Auto-Hide When Paused
              </span>
            </label>

            <label className="flex items-center gap-2 cursor-pointer">
              <input
                type="checkbox"
                checked={cfg.show_progress}
                onChange={(e) => patchCfg({ show_progress: e.target.checked })}
                className="w-4 h-4 accent-indigo-500 rounded"
              />
              <span>Progress Bar</span>
            </label>

            <label className="flex items-center gap-2 cursor-pointer">
              <input
                type="checkbox"
                checked={cfg.show_platform_badge}
                onChange={(e) => patchCfg({ show_platform_badge: e.target.checked })}
                className="w-4 h-4 accent-indigo-500 rounded"
              />
              <span>Platform Badge</span>
            </label>
          </div>
        </div>
      </div>

      {/* Live Overlay Preview */}
      <div className="bg-surface-800 border border-white/10 rounded-2xl p-8 flex flex-col items-center justify-center gap-6">
        <div className="flex items-center gap-2 text-xs uppercase tracking-widest text-zinc-500 font-semibold">
          <Sparkles className="w-3.5 h-3.5 text-indigo-400" />
          Live Meld / OBS Overlay Preview
          {isHiddenIdle && (
            <span className="ml-2 px-2 py-0.5 rounded bg-amber-500/15 text-amber-300 normal-case tracking-normal">
              Hidden on Stream (Paused)
            </span>
          )}
        </div>

        <div
          className={`flex items-center gap-4 w-full transition-all duration-300 bg-zinc-950/85 border border-white/15 shadow-2xl ${
            isPill ? "max-w-sm rounded-full py-2.5 pl-2.5 pr-5" : "max-w-md p-4 rounded-2xl"
          } ${isHiddenIdle ? "opacity-25 scale-95" : info.is_playing ? "opacity-100" : "opacity-55"}`}
        >
          {safeThumbnailUrl ? (
            <img
              src={safeThumbnailUrl}
              alt="Album Art"
              className={`object-cover flex-shrink-0 border border-white/15 ${
                isPill
                  ? "w-14 h-14 rounded-full"
                  : isVinyl
                  ? `w-20 h-20 rounded-full ${info.is_playing ? "animate-[spin_7s_linear_infinite]" : ""}`
                  : "w-20 h-20 rounded-xl"
              }`}
            />
          ) : (
            <div
              className={`bg-surface-700 flex items-center justify-center flex-shrink-0 border border-white/10 ${
                isPill ? "w-14 h-14 rounded-full" : isVinyl ? "w-20 h-20 rounded-full" : "w-20 h-20 rounded-xl"
              }`}
            >
              <Disc3 className={`w-8 h-8 text-indigo-400 ${info.is_playing ? "animate-spin" : ""}`} />
            </div>
          )}

          <div className="flex-1 min-w-0">
            {cfg.show_platform_badge && (
              <span
                className={`inline-block text-[10px] font-extrabold px-2 py-0.5 rounded-full uppercase tracking-wider mb-1 ${
                  info.platform === "spotify"
                    ? "bg-[#1db954] text-emerald-950"
                    : info.platform === "ytmusic"
                    ? "bg-red-600 text-white"
                    : "bg-indigo-600 text-white"
                }`}
              >
                {info.platform === "spotify"
                  ? "Spotify"
                  : info.platform === "ytmusic"
                  ? "YouTube Music"
                  : "Media"}
              </span>
            )}
            <div className="text-base font-bold text-white truncate">{info.title}</div>
            <div className="text-xs text-zinc-400 truncate mt-0.5">{info.artist || info.album}</div>

            {cfg.show_progress && (
              <div className="mt-2.5 space-y-1">
                <div className="h-1.5 bg-white/10 rounded-full overflow-hidden">
                  <div
                    className={`h-full bg-gradient-to-r ${barGradient} transition-all duration-500`}
                    style={{ width: `${pct}%` }}
                  />
                </div>
                <div className="flex justify-between text-[10px] font-mono text-zinc-500">
                  <span>{fmtTime(livePos)}</span>
                  <span>{fmtTime(info.duration_secs)}</span>
                </div>
              </div>
            )}
          </div>
        </div>

        <div className="w-full max-w-md space-y-1.5">
          <div className="text-xs text-zinc-400 font-medium">
            Meld Studio / OBS Browser Source URL (420 × 125)
          </div>
          <div className="flex gap-2">
            <input
              readOnly
              aria-label="Meld Studio / OBS Browser Source URL"
              value={obsUrl}
              className="flex-1 bg-surface-900 border border-white/10 rounded-lg px-3 py-2 text-xs font-mono text-emerald-300"
            />
            <button
              type="button"
              onClick={copyObsUrl}
              className="flex items-center gap-1.5 px-3.5 py-2 rounded-lg bg-surface-700 hover:bg-surface-600 text-xs font-semibold"
            >
              {copied ? <Check className="w-3.5 h-3.5 text-emerald-400" /> : <Copy className="w-3.5 h-3.5" />}
              {copied ? "Copied" : "Copy"}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
