import { ContainerExt, ExtractedVodMeta, RESOLUTIONS, ResolutionId } from "./types";

export function parseHmsToSecs(raw: string): number | null {
  const s = raw.trim();
  if (!s) return null;
  const parts = s.split(":").map((p) => p.trim());
  if (parts.length > 3) return null;
  let total = 0;
  for (const p of parts) {
    if (!p || !/^\d+(\.\d+)?$/.test(p)) return null;
    const val = Number(p);
    if (!Number.isFinite(val) || val < 0) return null;
    total = total * 60 + val;
  }
  return total;
}

export function formatSecsHms(secs: number): string {
  const safe = Math.max(0, Math.round(secs));
  const h = Math.floor(safe / 3600);
  const m = Math.floor((safe % 3600) / 60);
  const s = safe % 60;
  return `${String(h).padStart(2, "0")}:${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let val = bytes;
  let idx = 0;
  while (val >= 1024 && idx < units.length - 1) {
    val /= 1024;
    idx++;
  }
  return `${val >= 100 || idx === 0 ? val.toFixed(0) : val.toFixed(1)} ${units[idx]}`;
}

export function formatSpeed(bps: number): string {
  if (!Number.isFinite(bps) || bps <= 0) return "0 KB/s";
  return `${formatBytes(bps)}/s`;
}

export function formatCommas(num: number): string {
  return num.toLocaleString("en-US");
}

export function looksLikeSupportedKickUrl(raw: string): boolean {
  const t = raw.trim().toLowerCase();
  if (t.length < 12) return false;
  const isKick =
    t.includes("kick.com/") &&
    (t.includes("/videos/") ||
      t.includes("/video/") ||
      t.includes("/clips/") ||
      t.includes("/clip/") ||
      t.includes("clip="));
  const isDirect =
    (t.startsWith("http://") || t.startsWith("https://")) &&
    (t.includes(".m3u8") || t.includes(".mp4"));
  return isKick || isDirect;
}

export function computeEffectiveSlice(
  durationSecs: number | null,
  startTime: string,
  endTime: string
): { effectiveSecs: number | null; isSliced: boolean } {
  const s = parseHmsToSecs(startTime);
  const e = parseHmsToSecs(endTime);
  const isSliced = s !== null || e !== null;
  if (durationSecs === null || durationSecs <= 0) {
    if (s !== null && e !== null && e > s) {
      return { effectiveSecs: e - s, isSliced: true };
    }
    return { effectiveSecs: null, isSliced };
  }
  const start = Math.max(0, Math.min(s ?? 0, durationSecs));
  const end = Math.max(start, Math.min(e ?? durationSecs, durationSecs));
  return { effectiveSecs: Math.max(0, end - start), isSliced };
}

export function estimateSizeBytes(
  meta: ExtractedVodMeta,
  resolution: ResolutionId,
  startTime: string,
  endTime: string
): number | null {
  const { effectiveSecs } = computeEffectiveSlice(meta.durationSecs, startTime, endTime);
  if (!effectiveSecs || effectiveSecs <= 0) return null;
  const opt = RESOLUTIONS.find((r) => r.id === resolution) ?? RESOLUTIONS[0];
  let bps = opt.fallbackBps;
  if (resolution !== "audio" && meta.variants.length > 0) {
    const matched =
      meta.variants.find((v) => {
        const hOk = opt.maxHeight === null || v.height === 0 || v.height <= opt.maxHeight;
        const fOk = opt.maxFps === null || v.fps === null || v.fps <= opt.maxFps;
        return hOk && fOk;
      }) ?? meta.variants[0];
    if (matched.bandwidthBps > 0) {
      bps = matched.bandwidthBps;
    }
  }
  return Math.round((bps / 8) * effectiveSecs);
}

export function sanitizeFilename(rawTitle: string, fallback: string): string {
  const cleaned = rawTitle
    .replace(/[<>:"/\\|?*\x00-\x1F\s]+/g, " ")
    .replace(/^[.\s]+|[.\s]+$/g, "");
  const chosen = (cleaned || fallback).slice(0, 140).replace(/[.\s]+$/g, "");
  return chosen || "Kick_VOD";
}

export function effectiveExtension(ext: ContainerExt, resolution: ResolutionId, isDirectMp4: boolean): string {
  if (resolution === "audio") return "m4a";
  if (isDirectMp4) return "mp4";
  return ext;
}
