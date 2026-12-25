import type { ChatConfig, ChatMessage } from "../types";
import { getChatEventKind } from "./chatEvents";

let sharedAudioCtx: AudioContext | null = null;

function getAudioContext(): AudioContext | null {
  try {
    if (!sharedAudioCtx || sharedAudioCtx.state === "closed") {
      sharedAudioCtx = new AudioContext();
    }
    if (sharedAudioCtx.state === "suspended") {
      sharedAudioCtx.resume().catch(() => {});
    }
    return sharedAudioCtx;
  } catch {
    return null;
  }
}

// Unlock WebAudio on first user click so background tray chimes always work
if (typeof window !== "undefined") {
  const unlock = () => {
    getAudioContext();
    window.removeEventListener("pointerdown", unlock);
    window.removeEventListener("keydown", unlock);
  };
  window.addEventListener("pointerdown", unlock, { once: true });
  window.addEventListener("keydown", unlock, { once: true });
}

function withRunningAudioContext(play: (ctx: AudioContext) => void) {
  const ctx = getAudioContext();
  if (!ctx) return;
  if (ctx.state === "running") {
    play(ctx);
    return;
  }
  if (ctx.state === "suspended") {
    ctx
      .resume()
      .then(() => {
        if (ctx.state === "running") {
          play(ctx);
        }
      })
      .catch(() => {});
  }
}

export function playMuteBeep(muted: boolean) {
  withRunningAudioContext((ctx) => {
    const now = ctx.currentTime;
    try {
      const osc = ctx.createOscillator();
      const gain = ctx.createGain();
      osc.type = "sine";
      if (muted) {
        // Descending double-tone = MIC MUTED
        osc.frequency.setValueAtTime(620, now);
        osc.frequency.setValueAtTime(420, now + 0.06);
      } else {
        // Ascending double-tone = MIC LIVE
        osc.frequency.setValueAtTime(440, now);
        osc.frequency.setValueAtTime(660, now + 0.06);
      }
      gain.gain.setValueAtTime(0.14, now);
      gain.gain.exponentialRampToValueAtTime(0.001, now + 0.14);
      osc.connect(gain);
      gain.connect(ctx.destination);
      osc.start(now);
      osc.stop(now + 0.15);
    } catch {
      // ignore audio errors
    }
  });
}

export function playHeadphoneChime(
  style: string = "soft_pop",
  volume: number = 0.45,
  platform: string = "twitch"
) {
  withRunningAudioContext((ctx) => {
    const now = ctx.currentTime;
    const clampedVol = Math.max(0.02, Math.min(1.0, volume));

    try {
      if (style === "crystal_tick") {
        const osc = ctx.createOscillator();
        const gain = ctx.createGain();
        osc.type = "sine";
        osc.frequency.setValueAtTime(920, now);
        osc.frequency.exponentialRampToValueAtTime(1380, now + 0.08);
        gain.gain.setValueAtTime(clampedVol * 0.22, now);
        gain.gain.exponentialRampToValueAtTime(0.0008, now + 0.15);
        osc.connect(gain);
        gain.connect(ctx.destination);
        osc.start(now);
        osc.stop(now + 0.16);
        return;
      }

      if (style === "platform_tone") {
        const freqs: Record<string, [number, number]> = {
          twitch: [440, 659.25], // A4 -> E5
          "yt-h": [523.25, 659.25], // C5 -> E5
          "yt-v": [587.33, 783.99], // D5 -> G5
          kick: [493.88, 739.99], // B4 -> F#5
        };
        const [f1, f2] = freqs[platform] ?? [440, 660];
        const osc = ctx.createOscillator();
        const gain = ctx.createGain();
        osc.type = "triangle";
        osc.frequency.setValueAtTime(f1, now);
        osc.frequency.setValueAtTime(f2, now + 0.055);
        gain.gain.setValueAtTime(clampedVol * 0.2, now);
        gain.gain.exponentialRampToValueAtTime(0.0008, now + 0.17);
        osc.connect(gain);
        gain.connect(ctx.destination);
        osc.start(now);
        osc.stop(now + 0.18);
        return;
      }

      // Default: "soft_pop" — warm low-fatigue ear-candy bubble pop that never masks FPS footsteps
      const osc = ctx.createOscillator();
      const filter = ctx.createBiquadFilter();
      const gain = ctx.createGain();

      osc.type = "sine";
      osc.frequency.setValueAtTime(290, now);
      osc.frequency.exponentialRampToValueAtTime(540, now + 0.065);

      filter.type = "lowpass";
      filter.frequency.setValueAtTime(1100, now);

      gain.gain.setValueAtTime(0.001, now);
      gain.gain.linearRampToValueAtTime(clampedVol * 0.32, now + 0.01);
      gain.gain.exponentialRampToValueAtTime(0.0008, now + 0.095);

      osc.connect(filter);
      filter.connect(gain);
      gain.connect(ctx.destination);
      osc.start(now);
      osc.stop(now + 0.105);
    } catch {
      // ignore audio context errors
    }
  });
}

export function playAlertChime(volume: number = 0.45) {
  withRunningAudioContext((ctx) => {
    const now = ctx.currentTime;
    const clampedVol = Math.max(0.02, Math.min(1.0, volume));
    try {
      const notes = [523.25, 659.25, 783.99]; // C5 -> E5 -> G5 soft celebratory triad
      notes.forEach((freq, idx) => {
        const t = now + idx * 0.06;
        const osc = ctx.createOscillator();
        const gain = ctx.createGain();
        osc.type = "triangle";
        osc.frequency.setValueAtTime(freq, t);
        gain.gain.setValueAtTime(0.001, t);
        gain.gain.linearRampToValueAtTime(clampedVol * 0.22, t + 0.012);
        gain.gain.exponentialRampToValueAtTime(0.0008, t + 0.16);
        osc.connect(gain);
        gain.connect(ctx.destination);
        osc.start(t);
        osc.stop(t + 0.17);
      });
    } catch {
      // ignore audio context errors
    }
  });
}

export function isChatAlertEvent(msg: ChatMessage): boolean {
  return getChatEventKind(msg) !== null;
}

/**
 * Strict visual & audio highlight check: true when the streamer is directly @mentioned
 * or when a stream alert event arrives (Super Chat, Super Sticker, Sub, Gift Sub, Membership, Bits, Raid).
 */
export function isDirectMentionOrSuperChat(msg: ChatMessage, streamerName: string): boolean {
  if (isChatAlertEvent(msg)) {
    return true;
  }
  const cleanTag = streamerName.trim().replace(/^@+/, "").toLowerCase();
  const target = cleanTag || "streamer";
  const escaped = target.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const mentionRegex = new RegExp(`(^|\\s)@${escaped}(?=$|\\s|[.,!?:;)\\]])`, "i");
  return mentionRegex.test(msg.text);
}

export function isMessageMentionOrPriority(msg: ChatMessage, streamerName: string): boolean {
  if (isDirectMentionOrSuperChat(msg, streamerName)) {
    return true;
  }
  const priorityBadges = ["superchat", "vip", "moderator", "broadcaster"];
  return msg.badges.some((b) => priorityBadges.includes(b.toLowerCase()));
}

/**
 * Ensures dark Twitch/Kick user colors (like #000080 or #1a1a1a) stay crisp & readable on dark backgrounds.
 */
export function ensureReadableAuthorColor(hex?: string): string {
  const trimmed = hex?.trim();
  if (!trimmed || !/^#(?:[0-9a-fA-F]{3}|[0-9a-fA-F]{6})$/.test(trimmed)) {
    return "#a5b4fc";
  }
  let r: number, g: number, b: number;
  if (trimmed.length === 7) {
    r = parseInt(trimmed.slice(1, 3), 16);
    g = parseInt(trimmed.slice(3, 5), 16);
    b = parseInt(trimmed.slice(5, 7), 16);
  } else {
    r = parseInt(trimmed[1] + trimmed[1], 16);
    g = parseInt(trimmed[2] + trimmed[2], 16);
    b = parseInt(trimmed[3] + trimmed[3], 16);
  }
  const lum = 0.299 * r + 0.587 * g + 0.114 * b;
  if (lum < 85) {
    const boost = 105 - lum;
    const nr = Math.min(255, Math.round(r + boost));
    const ng = Math.min(255, Math.round(g + boost));
    const nb = Math.min(255, Math.round(b + boost));
    return `rgb(${nr}, ${ng}, ${nb})`;
  }
  return trimmed;
}

function sanitizeTextForTts(raw: string, maxChars: number): string {
  // Replace URLs with "link"
  let cleaned = raw.replace(/https?:\/\/\S+/gi, "link");
  // Convert raw Kick emote markup [emote:123:Name] into plain name
  cleaned = cleaned.replace(/\[emote:\d{1,16}:([^\s[\]]{1,64})\]/g, "$1");
  // Remove raw YouTube super sticker placeholder token
  cleaned = cleaned.replace(/:super_sticker:/g, "Super Sticker");
  // Collapse excessive repeated characters (e.g. "WWWWWWWW" -> "WWW")
  cleaned = cleaned.replace(/(.)\1{4,}/g, "$1$1$1");
  cleaned = cleaned.trim();
  if (!cleaned) return "";
  if (cleaned.length > maxChars) {
    cleaned = cleaned.slice(0, maxChars).trim() + "...";
  }
  return cleaned;
}

let ttsGeneration = 0;
const activeUtterances = new Set<SpeechSynthesisUtterance>();
let cachedVoices: SpeechSynthesisVoice[] = [];
let cancelCooldownUntil = 0;
const deferredUtterances: { gen: number; utter: SpeechSynthesisUtterance }[] = [];
let deferredTimer: ReturnType<typeof setTimeout> | null = null;

if (typeof window !== "undefined" && "speechSynthesis" in window) {
  const refreshVoices = () => {
    cachedVoices = window.speechSynthesis.getVoices();
  };
  refreshVoices();
  window.speechSynthesis.addEventListener?.("voiceschanged", refreshVoices);
}

function clearDeferredUtterances() {
  deferredUtterances.length = 0;
  if (deferredTimer !== null) {
    clearTimeout(deferredTimer);
    deferredTimer = null;
  }
}

export function stopWhisperTts() {
  if (typeof window !== "undefined" && "speechSynthesis" in window) {
    ttsGeneration += 1;
    activeUtterances.clear();
    clearDeferredUtterances();
    cancelCooldownUntil = 0;
    window.speechSynthesis.cancel();
  }
}

export function speakPrivateWhisperTts(msg: ChatMessage, cfg: ChatConfig, forceTest = false) {
  if (typeof window === "undefined" || !("speechSynthesis" in window)) return;
  if (!forceTest && !cfg.tts_enabled) return;

  if (!forceTest && cfg.tts_mode === "mentions_subs") {
    if (!isMessageMentionOrPriority(msg, cfg.streamer_name)) {
      return;
    }
  }

  const body = sanitizeTextForTts(msg.text, cfg.tts_max_chars || 120);
  const eventPrefix = msg.event_label?.replace(/•/g, " ").trim() || "";
  if (!body && !eventPrefix) return;

  // Prevent TTS lag backlog during rapid chat bursts using generation isolation
  if (
    (window.speechSynthesis.speaking || window.speechSynthesis.pending) &&
    activeUtterances.size >= 2
  ) {
    ttsGeneration += 1;
    activeUtterances.clear();
    clearDeferredUtterances();
    cancelCooldownUntil = Date.now() + 50;
    window.speechSynthesis.cancel();
  }

  const gen = ttsGeneration;
  const spoken = eventPrefix
    ? cfg.tts_read_author
      ? `${msg.author}, ${eventPrefix}: ${body}`
      : `${eventPrefix}: ${body}`
    : cfg.tts_read_author
    ? `${msg.author} says: ${body}`
    : body;
  const utter = new SpeechSynthesisUtterance(spoken);
  utter.volume = Math.max(0.05, Math.min(1.0, cfg.tts_volume ?? 0.55));
  utter.rate = Math.max(0.8, Math.min(1.8, cfg.tts_rate ?? 1.15));
  utter.pitch = 1.0;

  // Prefer natural English voice if available on Windows 11
  const voices = cachedVoices.length > 0 ? cachedVoices : window.speechSynthesis.getVoices();
  const preferred =
    voices.find((v) => /natural|aria|jenny|guy|zira|david/i.test(v.name) && v.lang.startsWith("en")) ||
    voices.find((v) => v.lang.startsWith("en"));
  if (preferred) {
    utter.voice = preferred;
  }

  activeUtterances.add(utter);
  const cleanup = () => {
    if (gen === ttsGeneration) {
      activeUtterances.delete(utter);
    }
  };
  utter.onend = cleanup;
  utter.onerror = cleanup;

  // WebView2 drops utterances queued within 50ms of cancel(); defer in FIFO order.
  const remainingCooldown = cancelCooldownUntil - Date.now();
  if (remainingCooldown > 0 || deferredUtterances.length > 0) {
    deferredUtterances.push({ gen, utter });
    if (deferredTimer === null) {
      deferredTimer = setTimeout(() => {
        deferredTimer = null;
        const queued = deferredUtterances.splice(0, deferredUtterances.length);
        for (const item of queued) {
          if (item.gen === ttsGeneration) {
            window.speechSynthesis.speak(item.utter);
          }
        }
      }, Math.max(0, remainingCooldown));
    }
  } else {
    window.speechSynthesis.speak(utter);
  }
}
