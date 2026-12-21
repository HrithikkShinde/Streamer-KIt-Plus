import React, { useSyncExternalStore } from "react";
import type { ChatEmote } from "../types";

const emoteCache = new Map<string, string>();
let emoteVersion = 0;
let fetchCompleted = false;
let fetchInFlight: Promise<void> | null = null;
const listeners = new Set<() => void>();

const SAFE_EMOTE_ID_RE = /^[A-Za-z0-9_-]{1,64}$/;
const KICK_INLINE_EMOTE_RE = /\[emote:(\d{1,16}):([^\s[\]]{1,64})\]/g;
const EMOTE_FETCH_TIMEOUT_MS = 8000;

const ALLOWED_EMOTE_HOSTS = new Set([
  "static-cdn.jtvnw.net",
  "cdn.7tv.app",
  "cdn.betterttv.net",
  "cdn.frankerfacez.com",
  "files.kick.com",
  "yt3.ggpht.com",
  "lh3.googleusercontent.com",
  "www.youtube.com",
  "youtube.com",
  "fonts.gstatic.com",
]);

function notifyEmoteListeners(): void {
  emoteVersion += 1;
  for (const listener of listeners) {
    listener();
  }
}

function subscribeEmotes(cb: () => void): () => void {
  listeners.add(cb);
  return () => {
    listeners.delete(cb);
  };
}

function getEmoteVersion(): number {
  return emoteVersion;
}

export function useEmotesVersion(): number {
  return useSyncExternalStore(subscribeEmotes, getEmoteVersion, getEmoteVersion);
}

export function isSafeEmoteUrl(raw: unknown): string | null {
  if (typeof raw !== "string") return null;
  const trimmed = raw.trim();
  if (!trimmed || trimmed.length > 512 || /[\s"'<>]/.test(trimmed)) {
    return null;
  }
  const normalized = trimmed.startsWith("//") ? `https:${trimmed}` : trimmed;
  try {
    const parsed = new URL(normalized);
    if (parsed.protocol !== "https:") return null;
    if (parsed.username || parsed.password || parsed.port) return null;
    if (!ALLOWED_EMOTE_HOSTS.has(parsed.hostname.toLowerCase())) return null;
    return parsed.toString();
  } catch {
    return null;
  }
}

async function fetchJsonWithTimeout(url: string): Promise<unknown> {
  const controller = new AbortController();
  const timer = globalThis.setTimeout(() => controller.abort(), EMOTE_FETCH_TIMEOUT_MS);
  try {
    const resp = await fetch(url, { signal: controller.signal });
    if (!resp.ok) {
      throw new Error(`HTTP ${resp.status}`);
    }
    return await resp.json();
  } finally {
    globalThis.clearTimeout(timer);
  }
}

export function preloadGlobalEmotes(): Promise<void> {
  if (fetchCompleted || typeof fetch === "undefined") {
    return Promise.resolve();
  }
  if (fetchInFlight) {
    return fetchInFlight;
  }

  const sizeBefore = emoteCache.size;

  fetchInFlight = Promise.allSettled([
    fetchJsonWithTimeout("https://7tv.io/v3/emote-sets/global").then((data) => {
      const emotes = (data as { emotes?: Array<{ name?: unknown; id?: unknown }> } | null)?.emotes;
      let added = 0;
      if (Array.isArray(emotes)) {
        for (const e of emotes) {
          if (
            typeof e?.name === "string" &&
            e.name.length > 0 &&
            typeof e?.id === "string" &&
            SAFE_EMOTE_ID_RE.test(e.id)
          ) {
            emoteCache.set(e.name, `https://cdn.7tv.app/emote/${e.id}/1x.webp`);
            added++;
          }
        }
      }
      return added;
    }),
    fetchJsonWithTimeout("https://api.betterttv.net/3/cached/emotes/global").then((list) => {
      let added = 0;
      if (Array.isArray(list)) {
        for (const e of list as Array<{ code?: unknown; id?: unknown }>) {
          if (
            typeof e?.code === "string" &&
            e.code.length > 0 &&
            typeof e?.id === "string" &&
            SAFE_EMOTE_ID_RE.test(e.id) &&
            !emoteCache.has(e.code)
          ) {
            emoteCache.set(e.code, `https://cdn.betterttv.net/emote/${e.id}/1x`);
            added++;
          }
        }
      }
      return added;
    }),
    fetchJsonWithTimeout("https://api.frankerfacez.com/v1/set/global").then((data) => {
      let added = 0;
      const sets = (
        data as {
          sets?: Record<
            string,
            { emoticons?: Array<{ name?: unknown; urls?: Record<string, unknown> }> }
          >;
        } | null
      )?.sets;
      if (sets && typeof sets === "object") {
        for (const set of Object.values(sets)) {
          const list = set?.emoticons;
          if (!Array.isArray(list)) continue;
          for (const e of list) {
            if (typeof e?.name !== "string" || !e.name || emoteCache.has(e.name)) continue;
            const rawUrl = e.urls?.["2"] ?? e.urls?.["1"] ?? e.urls?.["4"];
            const safe = isSafeEmoteUrl(rawUrl);
            if (safe) {
              emoteCache.set(e.name, safe);
              added++;
            }
          }
        }
      }
      return added;
    }),
  ])
    .then((results) => {
      const anySucceeded = results.some((r) => r.status === "fulfilled");
      if (anySucceeded && emoteCache.size > 0) {
        fetchCompleted = true;
      }
      if (emoteCache.size !== sizeBefore) {
        notifyEmoteListeners();
      }
    })
    .finally(() => {
      fetchInFlight = null;
    });

  return fetchInFlight;
}

export interface RenderedEmoteSegment {
  type: "text" | "emote";
  value: string;
  url?: string;
  isSticker?: boolean;
}

function buildMessageEmoteLookup(
  messageEmotes?: ChatEmote[]
): Map<string, { url: string; isSticker: boolean }> {
  const map = new Map<string, { url: string; isSticker: boolean }>();
  if (!Array.isArray(messageEmotes)) return map;
  for (const em of messageEmotes) {
    if (!em || typeof em.code !== "string" || !em.code) continue;
    const safeUrl = isSafeEmoteUrl(em.url);
    if (safeUrl) {
      map.set(em.code, { url: safeUrl, isSticker: Boolean(em.is_sticker) });
    }
  }
  return map;
}

function pushTextSegment(segments: RenderedEmoteSegment[], value: string): void {
  if (!value) return;
  const last = segments[segments.length - 1];
  if (last && last.type === "text") {
    last.value += value;
  } else {
    segments.push({ type: "text", value });
  }
}

export function tokenizeTextWithEmotes(
  text: string,
  messageEmotes?: ChatEmote[],
  platform?: string
): RenderedEmoteSegment[] {
  const msgMap = buildMessageEmoteLookup(messageEmotes);
  const kickAllowed = platform === undefined || platform === "kick";
  const hasKickInline = kickAllowed && text.includes("[emote:");
  if (emoteCache.size === 0 && msgMap.size === 0 && !hasKickInline) {
    return [{ type: "text", value: text }];
  }

  // First pass: extract any raw Kick [emote:id:name] inline tags even when adjacent without spaces
  const preChunks: RenderedEmoteSegment[] = [];
  if (hasKickInline) {
    let lastIndex = 0;
    KICK_INLINE_EMOTE_RE.lastIndex = 0;
    let match: RegExpExecArray | null;
    while ((match = KICK_INLINE_EMOTE_RE.exec(text)) !== null) {
      if (match.index > lastIndex) {
        preChunks.push({ type: "text", value: text.slice(lastIndex, match.index) });
      }
      const [, id, name] = match;
      preChunks.push({
        type: "emote",
        value: name,
        url: `https://files.kick.com/emotes/${id}/fullsize`,
        isSticker: false,
      });
      lastIndex = match.index + match[0].length;
    }
    if (lastIndex < text.length) {
      preChunks.push({ type: "text", value: text.slice(lastIndex) });
    }
  } else {
    preChunks.push({ type: "text", value: text });
  }

  // Collect colon-wrapped message emotes (e.g. YouTube :custom_emoji:) so adjacent :a::b: tokens match cleanly
  const colonCodes: string[] = [];
  for (const code of msgMap.keys()) {
    if (code.startsWith(":") && code.endsWith(":") && code.length >= 3) {
      colonCodes.push(code);
    }
  }

  const segments: RenderedEmoteSegment[] = [];
  for (const chunk of preChunks) {
    if (chunk.type === "emote") {
      segments.push(chunk);
      continue;
    }

    const parts = chunk.value.split(/(\s+)/);
    for (const part of parts) {
      if (!part) continue;
      if (/^\s+$/.test(part)) {
        pushTextSegment(segments, part);
        continue;
      }

      const exactMsg = msgMap.get(part);
      if (exactMsg) {
        segments.push({
          type: "emote",
          value: part,
          url: exactMsg.url,
          isSticker: exactMsg.isSticker,
        });
        continue;
      }

      // Split adjacent YouTube :emote1::emote2: tokens inside a non-whitespace word
      if (colonCodes.length > 0 && part.includes(":")) {
        let cursor = 0;
        let matchedColon = false;
        while (cursor < part.length) {
          let bestIdx = -1;
          let bestCode = "";
          for (const code of colonCodes) {
            const idx = part.indexOf(code, cursor);
            if (idx !== -1 && (bestIdx === -1 || idx < bestIdx)) {
              bestIdx = idx;
              bestCode = code;
            }
          }
          if (bestIdx === -1) {
            pushTextSegment(segments, part.slice(cursor));
            break;
          }
          matchedColon = true;
          if (bestIdx > cursor) {
            pushTextSegment(segments, part.slice(cursor, bestIdx));
          }
          const found = msgMap.get(bestCode)!;
          segments.push({
            type: "emote",
            value: bestCode,
            url: found.url,
            isSticker: found.isSticker,
          });
          cursor = bestIdx + bestCode.length;
        }
        if (matchedColon) {
          continue;
        }
      }

      const globalUrl = emoteCache.get(part);
      if (globalUrl) {
        segments.push({
          type: "emote",
          value: part,
          url: globalUrl,
          isSticker: false,
        });
      } else {
        pushTextSegment(segments, part);
      }
    }
  }

  return segments;
}

export function renderTextWithEmotes(
  text: string,
  messageEmotes?: ChatEmote[],
  platform?: string
): React.ReactNode {
  const segments = tokenizeTextWithEmotes(text, messageEmotes, platform);
  const hasAnyEmote = segments.some((s) => s.type === "emote");
  if (!hasAnyEmote) return text;

  return segments.map((seg, idx) => {
    if (seg.type === "emote" && seg.url) {
      return React.createElement("img", {
        key: `${idx}-${seg.value}`,
        src: seg.url,
        alt: seg.value,
        title: seg.value,
        decoding: "async",
        loading: "lazy",
        referrerPolicy: "no-referrer",
        className: seg.isSticker
          ? "inline-block h-[2.6em] w-auto align-middle mx-1 rounded"
          : "inline-block h-[1.35em] w-auto align-middle mx-0.5",
      });
    }
    return seg.value;
  });
}
