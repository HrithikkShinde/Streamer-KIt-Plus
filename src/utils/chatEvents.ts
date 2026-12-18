import type { ChatMessage } from "../types";

export interface ChatEventVisual {
  kind: string;
  label: string;
  badgeClass: string;
  feedRowClass: string;
  hudMinimalClass: string;
  hudGlassBorderClass: string;
  hudGlassBgRgb: string;
}

export function getChatEventKind(msg: ChatMessage): string | null {
  if (msg.event_type && msg.event_type.trim().length > 0) {
    return msg.event_type.trim().toLowerCase();
  }
  // Only fall back to explicit event-only badges (never permanent viewer badges like
  // "bits", "sub", or "member", which appear on every ordinary chat message).
  const lowerBadges = msg.badges.map((b) => b.toLowerCase());
  if (lowerBadges.includes("superchat")) return "superchat";
  if (lowerBadges.includes("supersticker")) return "supersticker";
  if (lowerBadges.includes("raid")) return "raid";
  if (lowerBadges.includes("gift")) return "gift_sub";
  if (lowerBadges.includes("resub")) return "sub";
  if (lowerBadges.includes("announcement")) return "announcement";
  return null;
}

export function getChatEventVisual(msg: ChatMessage): ChatEventVisual | null {
  const kind = getChatEventKind(msg);
  if (!kind) return null;

  const customLabel = msg.event_label?.trim();

  switch (kind) {
    case "superchat":
    case "supersticker":
      return {
        kind,
        label: customLabel || (kind === "supersticker" ? "SUPER STICKER" : "SUPER CHAT"),
        badgeClass: "bg-amber-400 text-zinc-950",
        feedRowClass: "bg-amber-500/15 border-l-2 border-amber-400",
        hudMinimalClass: "rounded bg-amber-500/25 pl-2 border-l-2 border-amber-400",
        hudGlassBorderClass: "border-l-2 border-l-amber-400",
        hudGlassBgRgb: "120, 83, 14",
      };
    case "bits":
      return {
        kind,
        label: customLabel || "CHEER • BITS",
        badgeClass: "bg-purple-500 text-white",
        feedRowClass: "bg-purple-500/15 border-l-2 border-purple-400",
        hudMinimalClass: "rounded bg-purple-500/25 pl-2 border-l-2 border-purple-400",
        hudGlassBorderClass: "border-l-2 border-l-purple-400",
        hudGlassBgRgb: "88, 28, 135",
      };
    case "gift_sub":
    case "gift_membership":
      return {
        kind,
        label: customLabel || (kind === "gift_membership" ? "GIFTED MEMBERSHIPS" : "GIFTED SUB"),
        badgeClass: "bg-fuchsia-500 text-white",
        feedRowClass: "bg-fuchsia-500/15 border-l-2 border-fuchsia-400",
        hudMinimalClass: "rounded bg-fuchsia-500/25 pl-2 border-l-2 border-fuchsia-400",
        hudGlassBorderClass: "border-l-2 border-l-fuchsia-400",
        hudGlassBgRgb: "112, 26, 117",
      };
    case "sub":
    case "membership":
      return {
        kind,
        label: customLabel || (kind === "membership" ? "NEW MEMBER" : "NEW SUB"),
        badgeClass: "bg-emerald-500 text-zinc-950",
        feedRowClass: "bg-emerald-500/15 border-l-2 border-emerald-400",
        hudMinimalClass: "rounded bg-emerald-500/25 pl-2 border-l-2 border-emerald-400",
        hudGlassBorderClass: "border-l-2 border-l-emerald-400",
        hudGlassBgRgb: "6, 95, 70",
      };
    case "raid":
      return {
        kind,
        label: customLabel || "RAID",
        badgeClass: "bg-sky-400 text-zinc-950",
        feedRowClass: "bg-sky-500/15 border-l-2 border-sky-400",
        hudMinimalClass: "rounded bg-sky-500/25 pl-2 border-l-2 border-sky-400",
        hudGlassBorderClass: "border-l-2 border-l-sky-400",
        hudGlassBgRgb: "12, 74, 110",
      };
    case "announcement":
      return {
        kind,
        label: customLabel || "ANNOUNCEMENT",
        badgeClass: "bg-indigo-500 text-white",
        feedRowClass: "bg-indigo-500/15 border-l-2 border-indigo-400",
        hudMinimalClass: "rounded bg-indigo-500/25 pl-2 border-l-2 border-indigo-400",
        hudGlassBorderClass: "border-l-2 border-l-indigo-400",
        hudGlassBgRgb: "49, 46, 129",
      };
    default:
      return {
        kind,
        label: customLabel || kind.toUpperCase(),
        badgeClass: "bg-amber-400 text-zinc-950",
        feedRowClass: "bg-amber-500/15 border-l-2 border-amber-400",
        hudMinimalClass: "rounded bg-amber-500/25 pl-2 border-l-2 border-amber-400",
        hudGlassBorderClass: "border-l-2 border-l-amber-400",
        hudGlassBgRgb: "120, 83, 14",
      };
  }
}
