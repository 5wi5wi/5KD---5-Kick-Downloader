import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import express from "express";
import { createServer as createViteServer } from "vite";

const PORT = Number(process.env.PORT) || 3000;
const AWS_ID = "196233775518";
const VIDDASTRAGE_PROXY = "https://cors.viddastrage.workers.dev/corsproxy/?apiurl=";
const CORS_LOL_PROXY = "https://api.cors.lol/?url=";
const PREFIXES_URL =
  "https://raw.githubusercontent.com/mortyobnoxious/kickvod-extractor/refs/heads/main/prefixes.json";
const CHROME_UA =
  "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36";

let cachedPrefixes: string[] | null = null;

interface StreamVariantMeta {
  label: string;
  height: number;
  fps: number | null;
  bandwidthBps: number;
  uri: string;
}

interface HlsSegment {
  index: number;
  startSecs: number;
  durationSecs: number;
  url: string;
  keyUri: string | null;
  keyIvHex: string | null;
  mediaSequence: number;
}

interface ExtractedMeta {
  m3u8Url: string;
  channelSlug: string;
  sessionTitle: string;
  durationFormatted: string;
  durationSecs: number | null;
  sourceType: string;
  thumbnailUrl: string | null;
  publishedAt: string | null;
  category: string | null;
  views: number | null;
  isClip: boolean;
  variants: StreamVariantMeta[];
  segmentCount: number;
}

function isTrustedKickStreamUrl(raw: string): boolean {
  try {
    const u = new URL(raw.trim());
    if (u.protocol !== "https:") return false;
    if (u.username || u.password) return false;
    const host = u.hostname.toLowerCase();
    return (
      host === "kick.com" ||
      host.endsWith(".kick.com") ||
      host.endsWith(".live-video.net") ||
      host.endsWith(".cloudfront.net") ||
      host.endsWith(".amazonaws.com")
    );
  } catch {
    return false;
  }
}

function formatSecsHms(secs: number): string {
  const safe = Math.max(0, Math.round(secs));
  const h = Math.floor(safe / 3600);
  const m = Math.floor((safe % 3600) / 60);
  const s = safe % 60;
  return `${String(h).padStart(2, "0")}:${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
}

function parseKickUtc(s: string): { ivsPath: string; timestampMs: number } | null {
  const t = s.trim();
  const match = /^(\d{4})-(\d{2})-(\d{2})[ Tt](\d{2}):(\d{2}):(\d{2})/.exec(t);
  if (!match) return null;
  const year = Number(match[1]);
  const month = Number(match[2]);
  const day = Number(match[3]);
  const hour = Number(match[4]);
  const minute = Number(match[5]);
  const second = Number(match[6]);
  if (month < 1 || month > 12 || day < 1 || day > 31 || hour > 23 || minute > 59 || second > 60) {
    return null;
  }
  const ms = Date.UTC(year, month - 1, day, hour, minute, Math.min(second, 59));
  return {
    ivsPath: `${year}/${month}/${day}/${hour}/${minute}`,
    timestampMs: ms,
  };
}

function uuidPrefixTimestampMs(uuid: string): number {
  const hex = uuid.replace(/-/g, "").slice(0, 12);
  if (hex.length < 12 || !/^[0-9a-fA-F]{12}$/.test(hex)) return 0;
  return Number.parseInt(hex, 16);
}

function parseKickUrl(rawUrl: string):
  | { kind: "direct"; url: string; isMp4: boolean }
  | { kind: "clip"; user: string; clipId: string }
  | { kind: "vod"; user: string; uuid: string }
  | { kind: "unknown" } {
  const trimmed = rawUrl.trim();
  const lower = trimmed.toLowerCase();
  if (lower.includes(".m3u8") || lower.includes(".mp4")) {
    return { kind: "direct", url: trimmed, isMp4: lower.includes(".mp4") && !lower.includes(".m3u8") };
  }

  let user = "";
  let uuid = "";
  let clipId = "";

  const qIdx = trimmed.indexOf("clip=");
  if (qIdx >= 0) {
    clipId = trimmed.slice(qIdx + 5).split(/[&#]/)[0];
  }

  const kickIdx = lower.indexOf("kick.com/");
  if (kickIdx >= 0) {
    const rest = trimmed.slice(kickIdx + "kick.com/".length);
    const parts = rest.split("/").map((p) => p.split(/[?#]/)[0]);
    const [p0 = "", p1 = "", p2 = ""] = parts;
    if (p1 === "videos") {
      user = p0;
      uuid = p2;
    } else if (p0 === "video") {
      uuid = p1;
    } else if (p1 === "clips") {
      user = p0;
      clipId = p2;
    } else if (p0 === "clips" || p0 === "clip") {
      clipId = p1;
    } else if (p0) {
      user = p0;
    }
  }

  if (clipId) return { kind: "clip", user, clipId };
  if (uuid) return { kind: "vod", user, uuid };
  return { kind: "unknown" };
}

function isValidKickPayload(parsed: unknown): boolean {
  if (Array.isArray(parsed)) return true;
  if (parsed && typeof parsed === "object") {
    const obj = parsed as Record<string, unknown>;
    if (obj.error !== undefined && obj.error !== null) return false;
    const msg = typeof obj.message === "string" ? obj.message : "";
    return !msg.includes("No query results") && !msg.includes("Not Found");
  }
  return false;
}

async function fetchJsonCandidate(
  url: string,
  label: string,
  errors: string[]
): Promise<unknown | null> {
  try {
    const resp = await fetch(url, {
      headers: {
        "User-Agent": CHROME_UA,
        Accept: "application/json, text/plain, */*",
        "Accept-Language": "en-US,en;q=0.9",
        Referer: "https://kick.com/",
      },
      signal: AbortSignal.timeout(12000),
    });
    if (!resp.ok) {
      errors.push(`${label}: HTTP ${resp.status}`);
      return null;
    }
    const text = (await resp.text()).trim();
    if (!text) {
      errors.push(`${label}: empty body`);
      return null;
    }
    const parsed = JSON.parse(text);
    if (isValidKickPayload(parsed)) return parsed;
    errors.push(`${label}: API error payload`);
    return null;
  } catch (err) {
    errors.push(`${label}: ${err instanceof Error ? err.message : "network error"}`);
    return null;
  }
}

async function getKickJson(
  targetUrl: string,
  logs: string[]
): Promise<{ data: unknown; viaProxy: boolean }> {
  const errors: string[] = [];
  const direct = await fetchJsonCandidate(targetUrl, "direct", errors);
  if (direct !== null) return { data: direct, viaProxy: false };

  const encoded = encodeURIComponent(targetUrl);
  const proxies: Array<[string, string]> = [
    ["viddastrage", `${VIDDASTRAGE_PROXY}${encoded}`],
    ["cors.lol", `${CORS_LOL_PROXY}${encoded}`],
  ];
  for (const [label, candidate] of proxies) {
    const res = await fetchJsonCandidate(candidate, label, errors);
    if (res !== null) {
      logs.push(`[extractor] Direct Kick API blocked; used fallback proxy (${label})`);
      return { data: res, viaProxy: true };
    }
  }
  throw new Error(errors.join(" | ") || `No response from Kick API (${targetUrl})`);
}

async function fetchTextWithKickHeaders(url: string): Promise<string | null> {
  try {
    const resp = await fetch(url, {
      headers: {
        "User-Agent": CHROME_UA,
        Origin: "https://kick.com",
        Referer: "https://kick.com/",
      },
      signal: AbortSignal.timeout(12000),
    });
    if (resp.ok) {
      const txt = await resp.text();
      if (txt.trim()) return txt;
    }
  } catch {
    // fallback below
  }
  try {
    const proxied = `${VIDDASTRAGE_PROXY}${encodeURIComponent(url)}`;
    const resp = await fetch(proxied, {
      headers: { "User-Agent": CHROME_UA },
      signal: AbortSignal.timeout(12000),
    });
    if (resp.ok) {
      const txt = await resp.text();
      if (txt.trim()) return txt;
    }
  } catch {
    // ignore
  }
  return null;
}

async function testM3u8Url(m3u8Url: string): Promise<boolean> {
  try {
    const resp = await fetch(m3u8Url, {
      headers: {
        "User-Agent": CHROME_UA,
        Range: "bytes=0-511",
        Origin: "https://kick.com",
        Referer: "https://kick.com/",
      },
      signal: AbortSignal.timeout(8000),
    });
    if (resp.ok) {
      const body = await resp.text();
      if (body.includes("#EXTM3U")) return true;
    }
  } catch {
    // fallback
  }
  try {
    const proxied = `${VIDDASTRAGE_PROXY}${encodeURIComponent(m3u8Url)}`;
    const resp = await fetch(proxied, {
      method: "HEAD",
      headers: { "User-Agent": CHROME_UA },
      signal: AbortSignal.timeout(8000),
    });
    return resp.ok;
  } catch {
    return false;
  }
}

async function getCachedPrefixes(logs: string[]): Promise<string[]> {
  if (cachedPrefixes) return cachedPrefixes;
  logs.push("[extractor] Fetching CDN prefixes list from kickvod-extractor...");
  try {
    const { data } = await getKickJson(PREFIXES_URL, logs);
    if (Array.isArray(data)) {
      cachedPrefixes = data.filter((v): v is string => typeof v === "string" && v.length > 0);
      return cachedPrefixes;
    }
  } catch {
    // ignore
  }
  return [];
}

function resolveRelativeUrl(baseUrl: string, relative: string): string {
  const rel = relative.trim();
  if (rel.startsWith("http://") || rel.startsWith("https://")) return rel;
  try {
    return new URL(rel, baseUrl).toString();
  } catch {
    return rel;
  }
}

function parseM3u8Attr(attrs: string, key: string): string | null {
  const regex = new RegExp(`(?:^|[,\\s:])${key}=(?:"([^"]*)"|([^,]*))`);
  const m = regex.exec(attrs);
  if (!m) return null;
  return (m[1] ?? m[2] ?? "").trim();
}

function inferFps(uri: string): number | null {
  const lower = uri.toLowerCase();
  if (lower.includes("p60") || lower.includes("60fps")) return 60;
  if (lower.includes("p50") || lower.includes("50fps")) return 50;
  if (lower.includes("p30") || lower.includes("30fps")) return 30;
  return null;
}

function parseMasterVariants(masterText: string): StreamVariantMeta[] {
  const variants: StreamVariantMeta[] = [];
  let pending: { height: number; fps: number | null; bw: number } | null = null;
  for (const rawLine of masterText.split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line) continue;
    if (line.startsWith("#EXT-X-STREAM-INF:")) {
      const attrs = line.slice("#EXT-X-STREAM-INF:".length);
      const res = parseM3u8Attr(attrs, "RESOLUTION");
      const height = res ? Number.parseInt(res.split("x")[1] ?? "0", 10) || 0 : 0;
      const fpsStr = parseM3u8Attr(attrs, "FRAME-RATE");
      const fpsVal = fpsStr ? Number.parseFloat(fpsStr) : NaN;
      const fps = Number.isFinite(fpsVal) && fpsVal > 0.5 && fpsVal <= 240 ? fpsVal : null;
      const bw = Number.parseInt(parseM3u8Attr(attrs, "BANDWIDTH") ?? "0", 10) || 0;
      pending = { height, fps, bw };
    } else if (!line.startsWith("#") && pending) {
      const fps = pending.fps ?? inferFps(line);
      const label =
        pending.height > 0 && fps !== null && fps >= 48
          ? `${pending.height}p${Math.round(fps)}`
          : pending.height > 0
            ? `${pending.height}p`
            : pending.bw > 0
              ? "Source"
              : "Stream";
      variants.push({
        label,
        height: pending.height,
        fps,
        bandwidthBps: pending.bw,
        uri: line,
      });
      pending = null;
    }
  }
  return variants.sort((a, b) => {
    if (b.height !== a.height) return b.height - a.height;
    const af = a.fps ?? 0;
    const bf = b.fps ?? 0;
    if (bf !== af) return bf - af;
    return b.bandwidthBps - a.bandwidthBps;
  });
}

function parseMediaSegments(
  mediaBaseUrl: string,
  mediaText: string
): { initSegmentUrl: string | null; segments: HlsSegment[]; totalDur: number } {
  let initSegmentUrl: string | null = null;
  let currentKeyUri: string | null = null;
  let currentKeyIv: string | null = null;
  let mediaSequence = 0;
  let pendingDur: number | null = null;
  let totalDur = 0;
  const segments: HlsSegment[] = [];

  for (const rawLine of mediaText.split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line) continue;
    if (line.startsWith("#EXT-X-MEDIA-SEQUENCE:")) {
      mediaSequence = Number.parseInt(line.slice("#EXT-X-MEDIA-SEQUENCE:".length).trim(), 10) || 0;
    } else if (line.startsWith("#EXT-X-MAP:")) {
      const uri = parseM3u8Attr(line.slice("#EXT-X-MAP:".length), "URI");
      if (uri) initSegmentUrl = resolveRelativeUrl(mediaBaseUrl, uri);
    } else if (line.startsWith("#EXT-X-KEY:")) {
      const attrs = line.slice("#EXT-X-KEY:".length);
      const method = (parseM3u8Attr(attrs, "METHOD") ?? "").toUpperCase();
      if (method === "AES-128") {
        const uri = parseM3u8Attr(attrs, "URI");
        currentKeyUri = uri ? resolveRelativeUrl(mediaBaseUrl, uri) : null;
        currentKeyIv = parseM3u8Attr(attrs, "IV");
      } else if (method === "NONE") {
        currentKeyUri = null;
        currentKeyIv = null;
      }
    } else if (line.startsWith("#EXTINF:")) {
      const num = Number.parseFloat(line.slice("#EXTINF:".length).split(",")[0].trim());
      if (Number.isFinite(num) && num > 0) pendingDur = num;
    } else if (!line.startsWith("#") && pendingDur !== null) {
      const idx = segments.length;
      segments.push({
        index: idx,
        startSecs: totalDur,
        durationSecs: pendingDur,
        url: resolveRelativeUrl(mediaBaseUrl, line),
        keyUri: currentKeyUri,
        keyIvHex: currentKeyIv,
        mediaSequence: mediaSequence + idx,
      });
      totalDur += pendingDur;
      pendingDur = null;
    }
  }
  return { initSegmentUrl, segments, totalDur };
}

function nonEmpty(obj: Record<string, unknown> | null | undefined, key: string): string | null {
  if (!obj) return null;
  const v = obj[key];
  if (typeof v !== "string") return null;
  const t = v.trim();
  return t.length > 0 ? t : null;
}

function formatKickDate(raw: string): string | null {
  const s = raw.trim();
  if (/^\d{8}$/.test(s)) return `${s.slice(0, 4)}-${s.slice(4, 6)}-${s.slice(6, 8)}`;
  if (/^\d{4}-\d{2}-\d{2}/.test(s)) return s.slice(0, 10);
  return null;
}

function extractCategory(obj: Record<string, unknown> | null | undefined): string | null {
  if (!obj) return null;
  const cats = obj.categories;
  if (Array.isArray(cats) && cats.length > 0 && cats[0] && typeof cats[0] === "object") {
    const name = nonEmpty(cats[0] as Record<string, unknown>, "name");
    if (name) return name;
  }
  if (obj.category && typeof obj.category === "object") {
    const name = nonEmpty(obj.category as Record<string, unknown>, "name");
    if (name) return name;
  }
  return nonEmpty(obj, "category");
}

function extractUrlsFromSrcset(raw: string | null): string[] {
  if (!raw) return [];
  return raw
    .split(",")
    .map((entry) => entry.trim().split(/\s+/)[0]?.trim() ?? "")
    .filter((u) => u.startsWith("http://") || u.startsWith("https://"));
}

function collectThumbUrls(...objs: Array<Record<string, unknown> | null | undefined>): string[] {
  const out = new Set<string>();
  const add = (candidate: string | null) => {
    const t = candidate?.trim() ?? "";
    if (t.startsWith("http://") || t.startsWith("https://")) out.add(t);
  };
  const visit = (obj: Record<string, unknown> | null | undefined, depth: number) => {
    if (!obj || depth > 2) return;
    add(nonEmpty(obj, "thumbnail_url"));
    add(nonEmpty(obj, "thumb"));
    add(nonEmpty(obj, "thumb_url"));
    if (obj.thumbnail && typeof obj.thumbnail === "object" && !Array.isArray(obj.thumbnail)) {
      const t = obj.thumbnail as Record<string, unknown>;
      add(nonEmpty(t, "src"));
      add(nonEmpty(t, "url"));
      extractUrlsFromSrcset(nonEmpty(t, "srcset")).forEach(add);
      extractUrlsFromSrcset(nonEmpty(t, "responsive")).forEach(add);
    } else {
      add(nonEmpty(obj, "thumbnail"));
    }
    if (depth < 2) {
      if (obj.livestream && typeof obj.livestream === "object") {
        visit(obj.livestream as Record<string, unknown>, depth + 1);
      }
      if (obj.video && typeof obj.video === "object") {
        visit(obj.video as Record<string, unknown>, depth + 1);
      }
    }
  };
  for (const o of objs) visit(o, 0);
  return [...out];
}

function extractThumb(obj: Record<string, unknown> | null | undefined): string | null {
  return collectThumbUrls(obj)[0] ?? null;
}

function extractDirectSource(...objs: Array<Record<string, unknown> | null | undefined>): string | null {
  const findIn = (obj: Record<string, unknown> | null | undefined, depth: number): string | null => {
    if (!obj || depth > 2) return null;
    for (const key of ["source", "playback_url", "stream_url", "m3u8_url"]) {
      const val = nonEmpty(obj, key);
      if (val && (val.startsWith("https://") || val.startsWith("http://"))) return val;
    }
    if (depth < 2) {
      if (obj.video && typeof obj.video === "object") {
        const v = findIn(obj.video as Record<string, unknown>, depth + 1);
        if (v) return v;
      }
      if (obj.livestream && typeof obj.livestream === "object") {
        const l = findIn(obj.livestream as Record<string, unknown>, depth + 1);
        if (l) return l;
      }
    }
    return null;
  };
  for (const o of objs) {
    const found = findIn(o, 0);
    if (found) return found;
  }
  return null;
}

function extractThumbIds(thumb: string): [string, string] | null {
  const normalized = thumb.replace(/\\\//g, "/").replace(/%2f/gi, "/");
  const marker = "video_thumbnails/";
  const idx = normalized.indexOf(marker);
  if (idx < 0) return null;
  const rest = normalized.slice(idx + marker.length).split(/[?#\s,"]/)[0] ?? "";
  const parts = rest.split("/");
  const session = parts[0]?.trim() ?? "";
  const segment = parts[1]?.trim() ?? "";
  return session && segment ? [session, segment] : null;
}

function extractViews(obj: Record<string, unknown> | null | undefined): number | null {
  if (!obj) return null;
  for (const k of ["views", "view_count", "viewer_count"]) {
    const raw = obj[k];
    const n = typeof raw === "number" ? raw : typeof raw === "string" ? Number.parseInt(raw, 10) : NaN;
    if (Number.isFinite(n) && n > 0) return n;
  }
  return null;
}

async function probeHlsMetadata(m3u8Url: string): Promise<{
  variants: StreamVariantMeta[];
  durationSecs: number | null;
  segmentCount: number;
}> {
  if (!m3u8Url.toLowerCase().includes(".m3u8")) {
    return { variants: [], durationSecs: null, segmentCount: 0 };
  }
  const masterText = await fetchTextWithKickHeaders(m3u8Url);
  if (!masterText || !masterText.includes("#EXTM3U")) {
    return { variants: [], durationSecs: null, segmentCount: 0 };
  }
  const rawVariants = masterText.includes("#EXT-X-STREAM-INF:")
    ? parseMasterVariants(masterText)
    : [];
  const deduped: StreamVariantMeta[] = [];
  for (const v of rawVariants) {
    const idx = deduped.findIndex((d) => d.label === v.label);
    if (idx >= 0) {
      if (v.bandwidthBps > deduped[idx].bandwidthBps) deduped[idx] = v;
    } else {
      deduped.push(v);
    }
  }

  const probeTarget =
    rawVariants.length > 0
      ? [...rawVariants].sort((a, b) => (a.height || 99999) - (b.height || 99999))[0]
      : null;

  const mediaUrl = probeTarget ? resolveRelativeUrl(m3u8Url, probeTarget.uri) : m3u8Url;
  const mediaText = probeTarget ? (await fetchTextWithKickHeaders(mediaUrl)) ?? "" : masterText;
  const { segments, totalDur } = parseMediaSegments(mediaUrl, mediaText);

  return {
    variants: deduped,
    durationSecs: totalDur > 0 ? totalDur : null,
    segmentCount: segments.length,
  };
}

async function extractKickStream(rawUrl: string): Promise<{ meta: ExtractedMeta; logs: string[] }> {
  const logs: string[] = [];
  const parsed = parseKickUrl(rawUrl);

  if (parsed.kind === "unknown") {
    throw new Error("Invalid Kick VOD/Clip URL (expected https://kick.com/{channel}/videos/{uuid})");
  }

  if (parsed.kind === "direct") {
    if (!isTrustedKickStreamUrl(parsed.url)) {
      throw new Error("Only trusted Kick/IVS HTTPS stream URLs are permitted.");
    }
    const stem =
      parsed.url
        .split("/")
        .pop()
        ?.split(/[?#]/)[0]
        .replace(/\.(m3u8|mp4)$/i, "") || (parsed.isMp4 ? "Kick_Clip" : "Kick_HLS_Stream");
    const probe = parsed.isMp4
      ? { variants: [], durationSecs: null, segmentCount: 0 }
      : await probeHlsMetadata(parsed.url);
    return {
      logs: [`[extractor] Probed direct media URL (${parsed.isMp4 ? "MP4" : "HLS"})`],
      meta: {
        m3u8Url: parsed.url,
        channelSlug: "kick_stream",
        sessionTitle: stem === "master" || stem === "playlist" ? "Kick_HLS_Stream" : stem,
        durationFormatted: probe.durationSecs
          ? formatSecsHms(probe.durationSecs)
          : parsed.isMp4
            ? "Clip"
            : "Live/VOD",
        durationSecs: probe.durationSecs,
        sourceType: parsed.isMp4 ? "Direct MP4 URL" : "Direct M3U8 URL",
        thumbnailUrl: null,
        publishedAt: null,
        category: null,
        views: null,
        isClip: parsed.isMp4,
        variants: probe.variants,
        segmentCount: probe.segmentCount,
      },
    };
  }

  if (parsed.kind === "clip") {
    logs.push(`[extractor] Fetching Kick clip metadata for '${parsed.clipId}'...`);
    const { data, viaProxy } = await getKickJson(
      `https://kick.com/api/v2/clips/${encodeURIComponent(parsed.clipId)}`,
      logs
    );
    const root = data as Record<string, unknown>;
    const clipObj = (root.clip as Record<string, unknown>) ?? root;
    const streamUrl =
      nonEmpty(clipObj, "clip_url") ?? nonEmpty(clipObj, "video_url") ?? nonEmpty(clipObj, "source");
    if (!streamUrl) throw new Error(`Clip '${parsed.clipId}' has no stream URL`);
    if (viaProxy && !isTrustedKickStreamUrl(streamUrl)) {
      throw new Error("Refused untrusted clip stream URL returned by fallback proxy");
    }
    const ch = (clipObj.channel as Record<string, unknown>) ?? null;
    const channelSlug = nonEmpty(ch, "username") ?? nonEmpty(ch, "slug") ?? (parsed.user || "kick_clip");
    const title = nonEmpty(clipObj, "title") ?? parsed.clipId;
    const durRaw = Number(clipObj.duration);
    const durationSecs = Number.isFinite(durRaw) && durRaw > 0 ? durRaw : null;
    const probe = streamUrl.toLowerCase().includes(".m3u8")
      ? await probeHlsMetadata(streamUrl)
      : { variants: [], durationSecs: null, segmentCount: 0 };
    const finalDur = durationSecs ?? probe.durationSecs;

    return {
      logs,
      meta: {
        m3u8Url: streamUrl,
        channelSlug,
        sessionTitle: title,
        durationFormatted: finalDur ? formatSecsHms(finalDur) : "Clip",
        durationSecs: finalDur,
        sourceType: "Kick Clip API",
        thumbnailUrl: extractThumb(clipObj),
        publishedAt: formatKickDate(nonEmpty(clipObj, "created_at") ?? nonEmpty(clipObj, "started_at") ?? ""),
        category: extractCategory(clipObj),
        views: extractViews(clipObj),
        isClip: true,
        variants: probe.variants,
        segmentCount: probe.segmentCount,
      },
    };
  }

  // VOD Extraction (v1 -> v2 UUIDv7 match -> AWS IVS CDN reconstruction)
  const { user, uuid } = parsed;
  let vodViaProxy = false;
  let vodObj: Record<string, unknown> | null = null;
  let v2Matched: Record<string, unknown> | null = null;
  let apiErr: string | null = null;

  try {
    const res = await getKickJson(`https://kick.com/api/v1/video/${encodeURIComponent(uuid)}`, logs);
    if (res.data && typeof res.data === "object" && !Array.isArray(res.data)) {
      vodViaProxy = res.viaProxy;
      vodObj = res.data as Record<string, unknown>;
    }
  } catch {
    // fallback to v2 channel listing
  }

  let v1ChannelMatched: Record<string, unknown> | null = null;

  const extractArray = (payload: unknown): Record<string, unknown>[] => {
    if (Array.isArray(payload)) return payload as Record<string, unknown>[];
    if (payload && typeof payload === "object") {
      const obj = payload as Record<string, unknown>;
      for (const k of ["data", "videos", "previous_livestreams"]) {
        if (Array.isArray(obj[k])) return obj[k] as Record<string, unknown>[];
      }
    }
    return [];
  };

  const findMatch = (items: Record<string, unknown>[]): Record<string, unknown> | null => {
    const uuidMs = uuidPrefixTimestampMs(uuid);
    const lowerUuid = uuid.toLowerCase();
    let timeFallback: Record<string, unknown> | null = null;
    for (const item of items) {
      const innerVid = (item.video as Record<string, unknown>) ?? null;
      const directMatch =
        nonEmpty(item, "vod_id")?.toLowerCase() === lowerUuid ||
        nonEmpty(item, "uuid")?.toLowerCase() === lowerUuid ||
        nonEmpty(innerVid, "uuid")?.toLowerCase() === lowerUuid ||
        nonEmpty(innerVid, "vod_id")?.toLowerCase() === lowerUuid;
      if (directMatch) return item;
      if (!timeFallback && uuidMs > 0) {
        for (const ds of [
          nonEmpty(innerVid, "created_at"),
          nonEmpty(item, "created_at"),
          nonEmpty(item, "start_time"),
        ]) {
          if (!ds) continue;
          const dt = parseKickUtc(ds);
          if (dt && Math.abs(dt.timestampMs - uuidMs) < 30_000) {
            timeFallback = item;
            break;
          }
        }
      }
    }
    return timeFallback;
  };

  const resolveInnerV1 = async (matched: Record<string, unknown> | null) => {
    if (!matched || extractDirectSource(vodObj, matched)) return;
    const innerVid = (matched.video as Record<string, unknown>) ?? null;
    const ids = new Set(
      [nonEmpty(innerVid, "uuid"), nonEmpty(matched, "vod_id"), nonEmpty(matched, "uuid")].filter(
        (x): x is string => Boolean(x) && x !== uuid
      )
    );
    for (const innerUuid of ids) {
      try {
        const innerRes = await getKickJson(
          `https://kick.com/api/v1/video/${encodeURIComponent(innerUuid)}`,
          logs
        );
        if (innerRes.data && typeof innerRes.data === "object" && !Array.isArray(innerRes.data)) {
          vodViaProxy = vodViaProxy || innerRes.viaProxy;
          vodObj = innerRes.data as Record<string, unknown>;
          break;
        }
      } catch {
        // ignore
      }
    }
  };

  const needChannelLookup =
    Boolean(user) &&
    (!vodObj ||
      (!extractDirectSource(vodObj) && !collectThumbUrls(vodObj).some((u) => extractThumbIds(u) !== null)));

  if (needChannelLookup) {
    logs.push(`[extractor] Querying v2 channel videos for '${user}' (UUIDv7 lookup)...`);
    try {
      const res = await getKickJson(
        `https://kick.com/api/v2/channels/${encodeURIComponent(user)}/videos`,
        logs
      );
      vodViaProxy = vodViaProxy || res.viaProxy;
      v2Matched = findMatch(extractArray(res.data));
    } catch (err) {
      apiErr = err instanceof Error ? err.message : "v2 lookup failed";
    }

    await resolveInnerV1(v2Matched);

    const needV1Channel =
      (!vodObj && !v2Matched) ||
      (!extractDirectSource(vodObj, v2Matched) &&
        !collectThumbUrls(vodObj, v2Matched).some((u) => extractThumbIds(u) !== null));

    if (needV1Channel) {
      try {
        const res = await getKickJson(
          `https://kick.com/api/v1/channels/${encodeURIComponent(user)}`,
          logs
        );
        vodViaProxy = vodViaProxy || res.viaProxy;
        const ch = res.data as Record<string, unknown>;
        if (Array.isArray(ch.previous_livestreams)) {
          v1ChannelMatched = findMatch(ch.previous_livestreams as Record<string, unknown>[]);
          await resolveInnerV1(v1ChannelMatched);
        }
      } catch {
        // ignore
      }
    }
  }

  const vod = vodObj ?? v2Matched ?? v1ChannelMatched;
  if (!vod) {
    throw new Error(apiErr ?? "VOD not found in Kick database");
  }

  const ls = (vod.livestream as Record<string, unknown>) ?? v2Matched ?? v1ChannelMatched;
  const channelSlug =
    nonEmpty((ls?.channel as Record<string, unknown>) ?? null, "slug") ??
    nonEmpty((vod.channel as Record<string, unknown>) ?? null, "slug") ??
    (user || "kick_vod");

  const sessionTitle =
    nonEmpty(ls, "session_title") ??
    nonEmpty(ls, "title") ??
    nonEmpty(vod, "session_title") ??
    nonEmpty(vod, "title") ??
    nonEmpty(v2Matched, "session_title") ??
    nonEmpty(v2Matched, "title") ??
    nonEmpty(v1ChannelMatched, "session_title") ??
    nonEmpty(v1ChannelMatched, "title") ??
    `${channelSlug} - ${uuid}`;

  const durRaw = Number(ls?.duration ?? vod.duration ?? v2Matched?.duration ?? 0);
  const totalSecs = durRaw > 100_000 ? Math.floor(durRaw / 1000) : Math.floor(durRaw);
  const baseDurSecs = totalSecs > 0 ? totalSecs : null;
  const allThumbUrls = collectThumbUrls(ls, vod, v2Matched, v1ChannelMatched);
  const thumbnailUrl = allThumbUrls[0] ?? null;
  const publishedAt =
    [
      nonEmpty(ls, "start_time"),
      nonEmpty(ls, "created_at"),
      nonEmpty(vod, "start_time"),
      nonEmpty(vod, "created_at"),
      nonEmpty(v2Matched, "start_time"),
      nonEmpty(v2Matched, "created_at"),
      nonEmpty(v1ChannelMatched, "start_time"),
      nonEmpty(v1ChannelMatched, "created_at"),
    ]
      .filter((x): x is string => Boolean(x))
      .map(formatKickDate)
      .find((x): x is string => Boolean(x)) ?? null;
  const category =
    extractCategory(ls) ??
    extractCategory(vod) ??
    extractCategory(v2Matched) ??
    extractCategory(v1ChannelMatched);
  const views =
    extractViews(vod) ??
    extractViews(ls) ??
    extractViews(v2Matched) ??
    extractViews(v1ChannelMatched);

  const buildResult = async (m3u8Url: string, sourceType: string) => {
    const probe = await probeHlsMetadata(m3u8Url);
    const finalDur = baseDurSecs ?? probe.durationSecs;
    return {
      logs,
      meta: {
        m3u8Url,
        channelSlug,
        sessionTitle,
        durationFormatted: finalDur ? formatSecsHms(finalDur) : "Full VOD",
        durationSecs: finalDur,
        sourceType,
        thumbnailUrl,
        publishedAt,
        category,
        views,
        isClip: false,
        variants: probe.variants,
        segmentCount: probe.segmentCount,
      },
    };
  };

  const directSource = extractDirectSource(vod, ls, v2Matched, v1ChannelMatched);
  if (directSource) {
    if (!vodViaProxy || isTrustedKickStreamUrl(directSource)) {
      logs.push("[extractor] Resolved direct HLS master URL from Kick API");
      return buildResult(directSource, "Source URL from API");
    }
    logs.push("[extractor] Refused untrusted stream URL from fallback proxy; trying IVS reconstruction...");
  }

  const innerVideo = (vod.video ?? v2Matched?.video) as Record<string, unknown> | undefined;
  if (vod.is_pruned === true || innerVideo?.is_pruned === true) {
    throw new Error("This Kick VOD has been pruned or removed by Kick");
  }

  // Reconstruct AWS IVS path from thumbnail & UTC timestamp when API omits source
  let thumbIds: [string, string] | null = null;
  for (const candidate of allThumbUrls) {
    thumbIds = extractThumbIds(candidate);
    if (thumbIds) break;
  }
  if (!thumbIds) {
    throw new Error(
      "Kick API returned no stream source URL and thumbnail has no video_thumbnails ID (VOD may be processing, private/restricted, or use a custom thumbnail)"
    );
  }
  const [session, segment] = thumbIds;

  const candidatePaths = new Set<string>();
  for (const rawTs of [
    nonEmpty(ls, "start_time"),
    nonEmpty(ls, "created_at"),
    nonEmpty(vod, "start_time"),
    nonEmpty(vod, "created_at"),
    nonEmpty(v2Matched, "start_time"),
    nonEmpty(v2Matched, "created_at"),
    nonEmpty(v1ChannelMatched, "start_time"),
    nonEmpty(v1ChannelMatched, "created_at"),
  ]) {
    if (!rawTs) continue;
    const dt = parseKickUtc(rawTs);
    if (dt) {
      candidatePaths.add(`ivs/v1/${AWS_ID}/${session}/${dt.ivsPath}/${segment}/media/hls/master.m3u8`);
    }
  }
  if (candidatePaths.size === 0) {
    throw new Error("Could not parse VOD creation timestamp");
  }

  logs.push("[extractor] Testing direct AWS IVS stream path...");
  for (const ivsPath of candidatePaths) {
    const candidate = `https://stream.kick.com/${ivsPath}`;
    if (await testM3u8Url(candidate)) {
      return buildResult(candidate, "Direct URL (no prefix)");
    }
  }

  const prefixes = await getCachedPrefixes(logs);
  for (const prefix of prefixes) {
    for (const ivsPath of candidatePaths) {
      const candidate = `https://stream.kick.com/${prefix}/${ivsPath}`;
      if (await testM3u8Url(candidate)) {
        return buildResult(candidate, `Found with prefix: ${prefix}`);
      }
    }
  }

  throw new Error("No working M3U8 URL found with available prefixes");
}

function decryptAes128(data: Buffer, key: Buffer, ivHex: string | null, seq: number): Buffer {
  let iv: Buffer;
  if (ivHex) {
    const clean = ivHex.replace(/^0x/i, "").padStart(32, "0");
    iv = Buffer.from(clean, "hex");
  } else {
    iv = Buffer.alloc(16, 0);
    iv.writeBigUInt64BE(BigInt(seq), 8);
  }
  const decipher = crypto.createDecipheriv("aes-128-cbc", key, iv);
  return Buffer.concat([decipher.update(data), decipher.final()]);
}

function selectVariant(variants: StreamVariantMeta[], resolutionId: string): StreamVariantMeta {
  if (resolutionId === "audio") {
    return [...variants].sort(
      (a, b) => (a.height || 99999) - (b.height || 99999) || (a.bandwidthBps || 9e9) - (b.bandwidthBps || 9e9)
    )[0];
  }
  const caps: Record<string, { maxH: number | null; maxFps: number | null }> = {
    "1080p60": { maxH: null, maxFps: null },
    "1080p": { maxH: 1080, maxFps: 35 },
    "720p60": { maxH: 720, maxFps: null },
    "720p": { maxH: 720, maxFps: 35 },
    "480p": { maxH: 480, maxFps: null },
    "360p": { maxH: 360, maxFps: null },
  };
  const cap = caps[resolutionId] ?? caps["1080p60"];
  return (
    variants.find((v) => {
      const hOk = cap.maxH === null || v.height === 0 || v.height <= cap.maxH;
      const fOk = cap.maxFps === null || v.fps === null || v.fps <= cap.maxFps;
      return hOk && fOk;
    }) ?? variants[0]
  );
}

function readProjectStatus() {
  let desktopVersion = "1.0.0";
  let androidMinSdk = 26;
  let androidTargetSdk = 35;
  let androidApkAsset = "5KD-android-universal.apk";

  try {
    const cargo = fs.readFileSync(path.resolve("Cargo.toml"), "utf8");
    const m = /version\s*=\s*"([^"]+)"/.exec(cargo);
    if (m) desktopVersion = m[1];
  } catch {
    // fallback
  }

  try {
    const gradle = fs.readFileSync(path.resolve("android/app/build.gradle.kts"), "utf8");
    const minM = /minSdk\s*=\s*(\d+)/.exec(gradle);
    const tgtM = /targetSdk\s*=\s*(\d+)/.exec(gradle);
    const apkM = /APK_ASSET_NAME",\s*"\\"([^"]+)\\""/.exec(gradle);
    if (minM) androidMinSdk = Number(minM[1]);
    if (tgtM) androidTargetSdk = Number(tgtM[1]);
    if (apkM) androidApkAsset = apkM[1];
  } catch {
    // fallback
  }

  return {
    desktopVersion,
    androidMinSdk,
    androidTargetSdk,
    androidApkAsset,
    workflowPlatforms: [
      { platform: "Windows", arch: "x86_64 (64-bit)", artifact: "5KD-windows-x86_64-setup.exe" },
      { platform: "Windows", arch: "ARM64", artifact: "5KD-windows-arm64-setup.exe" },
      { platform: "Linux", arch: "x86_64 (64-bit)", artifact: "5KD-linux-x86_64.tar.gz" },
      { platform: "macOS", arch: "Apple Silicon (M1–M4)", artifact: "5KD-macos-arm64.tar.gz" },
      { platform: "macOS", arch: "Intel (x86_64)", artifact: "5KD-macos-x86_64.tar.gz" },
      { platform: "Android", arch: `Universal (Android 8.0+ / API ${androidMinSdk}–${androidTargetSdk})`, artifact: androidApkAsset },
    ],
  };
}

async function startServer() {
  const app = express();
  app.use(express.json({ limit: "256kb" }));

  app.get("/api/project-status", (_req, res) => {
    res.json(readProjectStatus());
  });

  app.post("/api/extract", async (req, res) => {
    const rawUrl = typeof req.body?.url === "string" ? req.body.url.trim() : "";
    if (!rawUrl || rawUrl.length > 2048) {
      res.status(400).json({ error: "Please provide a valid Kick VOD, clip, or .m3u8 URL." });
      return;
    }
    try {
      const result = await extractKickStream(rawUrl);
      res.json(result);
    } catch (err) {
      res.status(422).json({
        error: err instanceof Error ? err.message : "Failed to extract Kick stream metadata.",
      });
    }
  });

  app.get("/api/download", async (req, res) => {
    const streamUrl = typeof req.query.url === "string" ? req.query.url.trim() : "";
    const resolution = typeof req.query.resolution === "string" ? req.query.resolution : "1080p60";
    const fileNameRaw = typeof req.query.filename === "string" ? req.query.filename : "Kick_VOD.ts";
    const startParam = typeof req.query.start === "string" && req.query.start !== "" ? Number(req.query.start) : null;
    const endParam = typeof req.query.end === "string" && req.query.end !== "" ? Number(req.query.end) : null;

    if (!streamUrl || !isTrustedKickStreamUrl(streamUrl)) {
      res.status(400).json({ error: "Untrusted or missing Kick stream URL." });
      return;
    }

    const safeFileName = fileNameRaw.replace(/[^a-zA-Z0-9._\- ()]/g, "_").slice(0, 160) || "Kick_VOD.ts";
    const ac = new AbortController();
    req.on("close", () => ac.abort());

    try {
      const isM3u8 = streamUrl.toLowerCase().includes(".m3u8");
      if (!isM3u8) {
        const upstream = await fetch(streamUrl, {
          headers: {
            "User-Agent": CHROME_UA,
            Origin: "https://kick.com",
            Referer: "https://kick.com/",
          },
          signal: ac.signal,
        });
        if (!upstream.ok || !upstream.body) {
          res.status(502).json({ error: `Upstream clip server returned HTTP ${upstream.status}` });
          return;
        }
        res.setHeader("Content-Type", "video/mp4");
        res.setHeader("Content-Disposition", `attachment; filename="${safeFileName}"`);
        const contentLen = upstream.headers.get("content-length");
        if (contentLen) res.setHeader("Content-Length", contentLen);

        const reader = upstream.body.getReader();
        while (true) {
          const { done, value } = await reader.read();
          if (done) break;
          if (!res.write(Buffer.from(value))) {
            await new Promise<void>((resolve) => res.once("drain", resolve));
          }
        }
        res.end();
        return;
      }

      const masterText = await fetchTextWithKickHeaders(streamUrl);
      if (!masterText || !masterText.includes("#EXTM3U")) {
        res.status(502).json({ error: "Failed to load HLS playlist." });
        return;
      }

      let mediaUrl = streamUrl;
      let mediaText = masterText;
      if (masterText.includes("#EXT-X-STREAM-INF:")) {
        const variants = parseMasterVariants(masterText);
        if (variants.length === 0) {
          res.status(502).json({ error: "No playable variants found in HLS playlist." });
          return;
        }
        const chosen = selectVariant(variants, resolution);
        mediaUrl = resolveRelativeUrl(streamUrl, chosen.uri);
        const fetched = await fetchTextWithKickHeaders(mediaUrl);
        if (!fetched) {
          res.status(502).json({ error: `Failed to fetch ${chosen.label} media playlist.` });
          return;
        }
        mediaText = fetched;
      }

      const { initSegmentUrl, segments } = parseMediaSegments(mediaUrl, mediaText);
      const startSecs = startParam !== null && Number.isFinite(startParam) && startParam >= 0 ? startParam : null;
      const endSecs = endParam !== null && Number.isFinite(endParam) && endParam > 0 ? endParam : null;

      const selected = segments.filter((seg) => {
        const segEnd = seg.startSecs + seg.durationSecs;
        const afterStart = startSecs === null || segEnd > startSecs;
        const beforeEnd = endSecs === null || seg.startSecs < endSecs;
        return afterStart && beforeEnd;
      });

      if (selected.length === 0) {
        res.status(400).json({ error: "No stream segments match the specified Start/End trim range." });
        return;
      }

      res.setHeader("Content-Type", "video/mp2t");
      res.setHeader("Content-Disposition", `attachment; filename="${safeFileName}"`);
      res.setHeader("X-FiveKD-Segments", String(selected.length));

      const keyCache = new Map<string, Buffer>();

      if (initSegmentUrl) {
        const initResp = await fetch(initSegmentUrl, {
          headers: { "User-Agent": CHROME_UA, Origin: "https://kick.com", Referer: "https://kick.com/" },
          signal: ac.signal,
        });
        if (initResp.ok) {
          res.write(Buffer.from(await initResp.arrayBuffer()));
        }
      }

      // Fetch in ordered batches of 6 concurrent segments and flush in order
      const BATCH = 6;
      for (let i = 0; i < selected.length; i += BATCH) {
        if (ac.signal.aborted) break;
        const slice = selected.slice(i, i + BATCH);
        const buffers = await Promise.all(
          slice.map(async (seg) => {
            const resp = await fetch(seg.url, {
              headers: { "User-Agent": CHROME_UA, Origin: "https://kick.com", Referer: "https://kick.com/" },
              signal: ac.signal,
            });
            if (!resp.ok) throw new Error(`Segment ${seg.index} HTTP ${resp.status}`);
            let buf: Buffer = Buffer.from(await resp.arrayBuffer());
            if (seg.keyUri) {
              let key = keyCache.get(seg.keyUri);
              if (!key) {
                const kResp = await fetch(seg.keyUri, {
                  headers: { "User-Agent": CHROME_UA },
                  signal: ac.signal,
                });
                if (!kResp.ok) throw new Error(`AES key HTTP ${kResp.status}`);
                key = Buffer.from(await kResp.arrayBuffer());
                keyCache.set(seg.keyUri, key);
              }
              buf = decryptAes128(buf, key, seg.keyIvHex, seg.mediaSequence);
            }
            return buf;
          })
        );

        for (const buf of buffers) {
          if (ac.signal.aborted) break;
          if (!res.write(buf)) {
            await new Promise<void>((resolve) => res.once("drain", resolve));
          }
        }
      }
      res.end();
    } catch (err) {
      if (!res.headersSent) {
        res.status(500).json({
          error: err instanceof Error ? err.message : "Stream download failed.",
        });
      } else {
        res.end();
      }
    }
  });

  if (process.env.NODE_ENV === "production") {
    const distDir = path.resolve("dist");
    app.use(express.static(distDir));
    app.get("*", (_req, res) => {
      res.sendFile(path.join(distDir, "index.html"));
    });
  } else {
    const vite = await createViteServer({
      server: { middlewareMode: true, hmr: false },
      appType: "spa",
    });
    app.use(vite.middlewares);
  }

  app.listen(PORT, "0.0.0.0", () => {
    console.log(`5KD Web Console listening on http://0.0.0.0:${PORT}`);
  });
}

startServer();
