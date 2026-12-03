import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  CheckCircle2,
  ClipboardPaste,
  Copy,
  Download,
  ExternalLink,
  Film,
  Info,
  Play,
  RefreshCw,
  Square,
  Terminal,
  Trash2,
  X,
} from "lucide-react";
import {
  AppTab,
  ContainerExt,
  DownloadItem,
  ExtractedVodMeta,
  PreviewState,
  ProjectInfo,
  RESOLUTIONS,
  ResolutionId,
} from "./types";
import {
  computeEffectiveSlice,
  effectiveExtension,
  estimateSizeBytes,
  formatBytes,
  formatCommas,
  formatSecsHms,
  formatSpeed,
  looksLikeSupportedKickUrl,
  parseHmsToSecs,
  sanitizeFilename,
} from "./utils";

const CONTAINERS: ContainerExt[] = ["mp4", "mkv", "ts"];
const ZOOM_STEPS = [100, 115, 130, 150];

function BrandMark({ size = 32 }: { size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 32 32"
      fill="none"
      aria-hidden="true"
      className="shrink-0"
    >
      <rect
        x="0.75"
        y="0.75"
        width="30.5"
        height="30.5"
        rx="6.5"
        fill="#0d0e10"
        stroke="#00e701"
        strokeWidth="1.35"
      />
      <path
        d="M22.08 8.64H10.88V15.68H19.52L22.08 17.92V21.76L19.52 23.68H10.56"
        stroke="#00e701"
        strokeWidth="3.36"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}

export default function App() {
  const [tab, setTab] = useState<AppTab>("downloads");
  const [zoom, setZoom] = useState<number>(100);
  const [urlInput, setUrlInput] = useState("");
  const [startTime, setStartTime] = useState("");
  const [endTime, setEndTime] = useState("");
  const [resolution, setResolution] = useState<ResolutionId>("1080p60");
  const [containerExt, setContainerExt] = useState<ContainerExt>("mp4");
  const [preview, setPreview] = useState<PreviewState>({ kind: "idle" });
  const [activeTrimHandle, setActiveTrimHandle] = useState<"start" | "end">("start");
  const [thumbFailed, setThumbFailed] = useState(false);

  const [activeDownloads, setActiveDownloads] = useState<DownloadItem[]>([]);
  const [completedDownloads, setCompletedDownloads] = useState<DownloadItem[]>([]);
  const [logs, setLogs] = useState<string[]>([
    "[info] 5KD — 5wi's Kick Downloader web broadcast console initialized.",
    "[info] Native Kick VOD/Clip extractor and concurrent HLS segment streamer ready.",
  ]);
  const [projectInfo, setProjectInfo] = useState<ProjectInfo | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [completedFilter, setCompletedFilter] = useState<"all" | "completed" | "failed">("all");

  const nextIdRef = useRef(1);
  const previewSeqRef = useRef(0);
  const debounceRef = useRef<number | null>(null);
  const abortMapRef = useRef<Map<number, AbortController>>(new Map());

  const pushLog = useCallback((line: string) => {
    const stamp = new Date().toLocaleTimeString("en-GB", { hour12: false });
    setLogs((prev) => {
      const next = [...prev, `${stamp} ${line}`];
      return next.length > 500 ? next.slice(next.length - 500) : next;
    });
  }, []);

  const flashNotice = useCallback((msg: string) => {
    setNotice(msg);
    window.setTimeout(() => {
      setNotice((cur) => (cur === msg ? null : cur));
    }, 3200);
  }, []);

  useEffect(() => {
    fetch("/api/project-status")
      .then((r) => (r.ok ? r.json() : null))
      .then((data: ProjectInfo | null) => {
        if (data) setProjectInfo(data);
      })
      .catch(() => {});
  }, []);

  const fetchPreview = useCallback(
    async (rawUrl: string) => {
      const trimmed = rawUrl.trim();
      if (!looksLikeSupportedKickUrl(trimmed)) {
        setPreview({ kind: "idle" });
        return;
      }
      const reqId = ++previewSeqRef.current;
      setThumbFailed(false);
      setPreview({ kind: "loading", url: trimmed });
      try {
        const resp = await fetch("/api/extract", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ url: trimmed }),
        });
        const data = await resp.json();
        if (reqId !== previewSeqRef.current) return;
        if (!resp.ok || !data.meta) {
          const msg = data.error || "Could not extract Kick VOD metadata.";
          setPreview({ kind: "error", url: trimmed, message: msg });
          pushLog(`[extractor error] ${msg}`);
          return;
        }
        if (Array.isArray(data.logs)) {
          data.logs.forEach((l: string) => pushLog(l));
        }
        setPreview({ kind: "ready", sourceUrl: trimmed, meta: data.meta as ExtractedVodMeta });
      } catch (err) {
        if (reqId !== previewSeqRef.current) return;
        const msg = err instanceof Error ? err.message : "Network error while probing Kick URL.";
        setPreview({ kind: "error", url: trimmed, message: msg });
        pushLog(`[extractor error] ${msg}`);
      }
    },
    [pushLog]
  );

  const handleUrlChange = useCallback(
    (nextVal: string, immediate = false) => {
      setUrlInput(nextVal);
      if (debounceRef.current !== null) {
        window.clearTimeout(debounceRef.current);
        debounceRef.current = null;
      }
      const trimmed = nextVal.trim();
      if (!trimmed || !looksLikeSupportedKickUrl(trimmed)) {
        previewSeqRef.current++;
        setPreview({ kind: "idle" });
        return;
      }
      if (immediate) {
        void fetchPreview(trimmed);
      } else {
        debounceRef.current = window.setTimeout(() => {
          void fetchPreview(trimmed);
        }, 420);
      }
    },
    [fetchPreview]
  );

  const handlePaste = useCallback(async () => {
    try {
      const text = (await navigator.clipboard.readText()).trim();
      if (!text) {
        flashNotice("Clipboard is empty.");
        return;
      }
      handleUrlChange(text, true);
    } catch {
      flashNotice("Clipboard access blocked by browser. Paste directly into the URL field.");
    }
  }, [flashNotice, handleUrlChange]);

  const applyTrimBounds = useCallback((startS: number, endS: number, duration: number) => {
    const dur = Math.max(0.5, duration);
    const minGap = dur > 2 ? 1 : Math.max(0.1, dur * 0.1);
    const s = Math.max(0, Math.min(startS, Math.max(0, dur - minGap)));
    const e = Math.max(Math.min(s + minGap, dur), Math.min(endS, dur));
    setStartTime(s <= 0.05 ? "" : formatSecsHms(s));
    setEndTime(dur - e <= 0.05 ? "" : formatSecsHms(e));
  }, []);

  const cancelDownload = useCallback(
    (id: number) => {
      const ac = abortMapRef.current.get(id);
      if (ac) {
        ac.abort();
        abortMapRef.current.delete(id);
      }
      setActiveDownloads((prev) => {
        const target = prev.find((d) => d.id === id);
        if (target) {
          setCompletedDownloads((hist) => [
            { ...target, status: "canceled", statusText: "Canceled by user" },
            ...hist.slice(0, 49),
          ]);
          pushLog(`[cancel] Canceled download #${id}: ${target.title}`);
        }
        return prev.filter((d) => d.id !== id);
      });
    },
    [pushLog]
  );

  const startDownload = useCallback(async () => {
    const rawUrl = urlInput.trim();
    if (!rawUrl) return;

    const id = nextIdRef.current++;
    const ac = new AbortController();
    abortMapRef.current.set(id, ac);

    const prefetched =
      preview.kind === "ready" && preview.sourceUrl === rawUrl ? preview.meta : null;
    const chosenRes = resolution;
    const chosenExt = containerExt;
    const chosenStart = startTime.trim();
    const chosenEnd = endTime.trim();
    const resObj = RESOLUTIONS.find((r) => r.id === chosenRes) ?? RESOLUTIONS[0];

    const initialItem: DownloadItem = {
      id,
      title: prefetched ? `${prefetched.sessionTitle} (${prefetched.durationFormatted})` : `Extracting: ${rawUrl}`,
      url: rawUrl,
      m3u8Url: prefetched?.m3u8Url ?? "",
      fileName: "",
      specs: `${resObj.shortLabel} · ${chosenExt.toUpperCase()}`,
      progress: 0,
      bytesLoaded: 0,
      bytesTotal: prefetched ? estimateSizeBytes(prefetched, chosenRes, chosenStart, chosenEnd) : null,
      speedBps: 0,
      statusText: prefetched ? "Preparing stream..." : "Extracting master M3U8 URL from Kick...",
      status: "active",
      createdAt: new Date().toLocaleTimeString("en-GB", { hour12: false }),
    };

    setActiveDownloads((prev) => [initialItem, ...prev]);
    setUrlInput("");
    setStartTime("");
    setEndTime("");
    setPreview({ kind: "idle" });

    try {
      let meta = prefetched;
      if (!meta) {
        pushLog(`[extractor] Analyzing URL: ${rawUrl}`);
        const resp = await fetch("/api/extract", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ url: rawUrl }),
          signal: ac.signal,
        });
        const data = await resp.json();
        if (!resp.ok || !data.meta) {
          throw new Error(data.error || "Extraction failed");
        }
        if (Array.isArray(data.logs)) data.logs.forEach((l: string) => pushLog(l));
        meta = data.meta as ExtractedVodMeta;
      }

      const isDirectMp4 = !meta.m3u8Url.toLowerCase().includes(".m3u8");
      const outExt = effectiveExtension(chosenExt, chosenRes, isDirectMp4);
      const fallback = meta.channelSlug ? `${meta.channelSlug}_VOD` : "Kick_VOD";
      const fileName = `${sanitizeFilename(meta.sessionTitle, fallback)}.${isDirectMp4 ? "mp4" : outExt === "mp4" || outExt === "mkv" ? "ts" : outExt}`;
      const estTotal = estimateSizeBytes(meta, chosenRes, chosenStart, chosenEnd);

      setActiveDownloads((prev) =>
        prev.map((item) =>
          item.id === id
            ? {
                ...item,
                title: `${meta!.sessionTitle} (${meta!.durationFormatted})`,
                m3u8Url: meta!.m3u8Url,
                fileName,
                bytesTotal: estTotal,
                statusText: "Streaming segments...",
              }
            : item
        )
      );

      const startSec = parseHmsToSecs(chosenStart);
      const endSec = parseHmsToSecs(chosenEnd);
      const qs = new URLSearchParams({
        url: meta.m3u8Url,
        resolution: chosenRes,
        filename: fileName,
      });
      if (startSec !== null) qs.set("start", String(startSec));
      if (endSec !== null) qs.set("end", String(endSec));

      pushLog(`[download] Streaming '${fileName}' (${resObj.shortLabel})...`);
      const dlResp = await fetch(`/api/download?${qs.toString()}`, { signal: ac.signal });
      if (!dlResp.ok || !dlResp.body) {
        const errJson = await dlResp.json().catch(() => null);
        throw new Error(errJson?.error || `Stream HTTP ${dlResp.status}`);
      }

      const contentLenHeader = dlResp.headers.get("content-length");
      const exactTotal = contentLenHeader ? Number(contentLenHeader) : estTotal;
      const reader = dlResp.body.getReader();
      const chunks: BlobPart[] = [];
      let loaded = 0;
      const startedAt = performance.now();
      let lastUiUpdate = 0;

      while (true) {
        const { done, value } = await reader.read();
        if (done) break;
        if (value) {
          chunks.push(value);
          loaded += value.byteLength;
          const now = performance.now();
          if (now - lastUiUpdate >= 100) {
            lastUiUpdate = now;
            const elapsedSec = Math.max(0.1, (now - startedAt) / 1000);
            const speed = loaded / elapsedSec;
            const ratio = exactTotal && exactTotal > 0 ? Math.min(0.99, loaded / exactTotal) : 0.35;
            setActiveDownloads((prev) =>
              prev.map((item) =>
                item.id === id
                  ? {
                      ...item,
                      progress: ratio,
                      bytesLoaded: loaded,
                      bytesTotal: exactTotal,
                      speedBps: speed,
                      statusText: `${formatBytes(loaded)}${exactTotal ? ` / ~${formatBytes(exactTotal)}` : ""} · ${formatSpeed(speed)}`,
                    }
                  : item
              )
            );
          }
        }
      }

      const blob = new Blob(chunks, { type: isDirectMp4 ? "video/mp4" : "video/mp2t" });
      const blobUrl = URL.createObjectURL(blob);
      const anchor = document.createElement("a");
      anchor.href = blobUrl;
      anchor.download = fileName;
      document.body.appendChild(anchor);
      anchor.click();
      anchor.remove();
      window.setTimeout(() => URL.revokeObjectURL(blobUrl), 60_000);

      pushLog(`[done] Saved '${fileName}' (${formatBytes(loaded)})`);
      abortMapRef.current.delete(id);

      setActiveDownloads((prev) => {
        const finished = prev.find((d) => d.id === id);
        if (finished) {
          setCompletedDownloads((hist) => [
            {
              ...finished,
              progress: 1,
              bytesLoaded: loaded,
              status: "completed",
              statusText: `Saved ${fileName} (${formatBytes(loaded)})`,
            },
            ...hist.slice(0, 49),
          ]);
        }
        return prev.filter((d) => d.id !== id);
      });
    } catch (err) {
      abortMapRef.current.delete(id);
      if (ac.signal.aborted) return;
      const msg = err instanceof Error ? err.message : "Download failed";
      pushLog(`[error] Download #${id} failed: ${msg}`);
      setActiveDownloads((prev) => {
        const failed = prev.find((d) => d.id === id);
        if (failed) {
          setCompletedDownloads((hist) => [
            { ...failed, status: "failed", statusText: msg },
            ...hist.slice(0, 49),
          ]);
        }
        return prev.filter((d) => d.id !== id);
      });
    }
  }, [containerExt, endTime, preview, pushLog, resolution, startTime, urlInput]);

  const filteredCompleted = useMemo(() => {
    if (completedFilter === "all") return completedDownloads;
    if (completedFilter === "completed") return completedDownloads.filter((d) => d.status === "completed");
    return completedDownloads.filter((d) => d.status !== "completed");
  }, [completedDownloads, completedFilter]);

  const canDownload = urlInput.trim().length > 0;

  return (
    <div
      className="min-h-screen bg-black text-[#F4F6F8] flex flex-col md:flex-row"
      style={{ fontSize: `${zoom}%` }}
    >
      {/* Desktop Left Sidebar (240px fixed chrome, zero shadows, 1px hairline border) */}
      <aside className="hidden md:flex md:w-[240px] shrink-0 flex-col bg-[#0D0E10] border-r border-[#1F2328] select-none">
        <div className="px-4 py-4 border-b border-[#1F2328] flex items-center gap-3">
          <BrandMark size={30} />
          <div className="min-w-0">
            <div className="text-[15px] font-bold leading-tight text-[#F4F6F8] truncate">5KD</div>
            <div className="text-[11.5px] text-[#8B949E] truncate">Kick Downloader</div>
          </div>
        </div>

        <nav className="flex-1 p-3 space-y-1" aria-label="Primary navigation">
          {(
            [
              { id: "downloads", label: "Downloads", icon: Download, count: activeDownloads.length },
              { id: "terminal", label: "Terminal", icon: Terminal, count: 0 },
              { id: "completed", label: "Completed", icon: CheckCircle2, count: completedDownloads.length },
              { id: "about", label: "About", icon: Info, count: 0 },
            ] as const
          ).map((item) => {
            const Icon = item.icon;
            const active = tab === item.id;
            return (
              <button
                key={item.id}
                type="button"
                onClick={() => setTab(item.id)}
                className={`w-full flex items-center justify-between px-3 py-2.5 rounded-[7px] text-[13px] font-medium transition-colors duration-150 whitespace-nowrap cursor-pointer border ${
                  active
                    ? "bg-[#001603] border-[#00E701] text-[#00E701]"
                    : "bg-transparent border-transparent text-[#8B949E] hover:bg-[#15171A] hover:text-[#F4F6F8]"
                }`}
              >
                <span className="flex items-center gap-2.5">
                  <Icon className="w-4 h-4 shrink-0" />
                  <span>{item.label}</span>
                </span>
                {item.count > 0 && (
                  <span className="tabular-telemetry text-[11px] font-bold">
                    {item.count}
                  </span>
                )}
              </button>
            );
          })}
        </nav>

        {/* UI Zoom Control from DESIGN.md (100% - 150%) */}
        <div className="p-3 border-t border-[#1F2328] space-y-2">
          <div className="flex items-center justify-between text-[11.5px] text-[#8B949E]">
            <span>UI Zoom</span>
            <span className="tabular-telemetry text-[#F4F6F8] font-semibold">{zoom}%</span>
          </div>
          <div className="grid grid-cols-4 gap-1">
            {ZOOM_STEPS.map((step) => (
              <button
                key={step}
                type="button"
                onClick={() => setZoom(step)}
                className={`py-1 rounded-[5px] text-[11px] tabular-telemetry font-semibold border transition-colors cursor-pointer ${
                  zoom === step
                    ? "bg-[#001603] border-[#00E701] text-[#00E701]"
                    : "bg-[#15171A] border-[#1F2328] text-[#8B949E] hover:border-[#2E343C] hover:text-[#F4F6F8]"
                }`}
              >
                {step}%
              </button>
            ))}
          </div>
        </div>
      </aside>

      {/* Mobile Top Header */}
      <header className="md:hidden flex items-center justify-between px-4 py-3 bg-[#0D0E10] border-b border-[#1F2328]">
        <div className="flex items-center gap-2.5">
          <BrandMark size={26} />
          <span className="text-[15px] font-bold text-[#F4F6F8] whitespace-nowrap">5KD</span>
        </div>
        <span className="tabular-telemetry text-[11.5px] font-bold text-[#00E701]">
          v{projectInfo?.desktopVersion ?? "1.0.0"}
        </span>
      </header>

      {/* Main Content Canvas */}
      <main className="flex-1 min-w-0 bg-black overflow-y-auto pb-20 md:pb-8">
        <div className="max-w-[1040px] mx-auto px-4 md:px-7 py-5 space-y-5">
          {notice && (
            <div
              role="status"
              className="flex items-center justify-between px-3.5 py-2.5 rounded-[7px] bg-[#15171A] border border-[#2E343C] text-[12.5px] text-[#F4F6F8]"
            >
              <span>{notice}</span>
              <button
                type="button"
                onClick={() => setNotice(null)}
                aria-label="Dismiss message"
                className="text-[#8B949E] hover:text-[#F4F6F8] p-1 cursor-pointer"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>
          )}

          {/* TAB 1: DOWNLOADS */}
          {tab === "downloads" && (
            <div className="space-y-5">
              {/* Broadcast Console Control Card */}
              <section className="bg-[#0D0E10] border border-[#1F2328] rounded-[7px] p-4 space-y-4">
                <div className="flex flex-col sm:flex-row gap-2.5">
                  <div className="relative flex-1">
                    <input
                      type="url"
                      value={urlInput}
                      onChange={(e) => handleUrlChange(e.target.value, false)}
                      onKeyDown={(e) => {
                        if (e.key === "Enter" && canDownload) void startDownload();
                      }}
                      placeholder="Paste Kick VOD, clip, or .m3u8 URL (e.g. https://kick.com/channel/videos/...)"
                      aria-label="Kick VOD or clip URL"
                      className="w-full h-11 px-3.5 pr-9 rounded-[7px] bg-[#15171A] border border-[#1F2328] focus:border-[#00E701] focus:outline-none text-[13px] text-[#F4F6F8] placeholder:text-[#8B949E]"
                    />
                    {urlInput && (
                      <button
                        type="button"
                        onClick={() => handleUrlChange("", false)}
                        aria-label="Clear URL"
                        className="absolute right-2.5 top-1/2 -translate-y-1/2 text-[#8B949E] hover:text-[#F4F6F8] p-1 cursor-pointer"
                      >
                        <X className="w-4 h-4" />
                      </button>
                    )}
                  </div>

                  <div className="flex items-center gap-2 shrink-0">
                    <button
                      type="button"
                      onClick={() => void handlePaste()}
                      className="h-11 px-4 rounded-[7px] bg-[#15171A] border border-[#1F2328] hover:border-[#2E343C] text-[12.5px] font-semibold text-[#F4F6F8] flex items-center gap-2 whitespace-nowrap cursor-pointer transition-colors"
                    >
                      <ClipboardPaste className="w-4 h-4" />
                      <span>Paste</span>
                    </button>

                    <button
                      type="button"
                      disabled={!canDownload}
                      onClick={() => void startDownload()}
                      className={`h-11 px-5 rounded-[7px] text-[13px] font-bold flex items-center gap-2 whitespace-nowrap border transition-colors ${
                        canDownload
                          ? "bg-[#00E701] border-[#00E701] text-black hover:brightness-105 cursor-pointer"
                          : "bg-[#15171A] border-[#1F2328] text-[#8B949E] cursor-not-allowed"
                      }`}
                    >
                      <Play className="w-4 h-4 fill-current" />
                      <span>Download</span>
                    </button>
                  </div>
                </div>

                <div className="border-t border-[#1F2328] pt-3.5 grid grid-cols-1 md:grid-cols-12 gap-3 items-end">
                  {/* Time Slicing */}
                  <div className="md:col-span-3">
                    <label className="block text-[11.5px] text-[#8B949E] mb-1">Start (-ss)</label>
                    <input
                      type="text"
                      value={startTime}
                      onChange={(e) => setStartTime(e.target.value)}
                      placeholder="00:00:00"
                      className="w-full h-10 px-3 rounded-[7px] bg-[#15171A] border border-[#1F2328] focus:border-[#00E701] focus:outline-none tabular-telemetry text-[12.5px] text-[#F4F6F8] placeholder:text-[#8B949E]"
                    />
                  </div>
                  <div className="md:col-span-3">
                    <label className="block text-[11.5px] text-[#8B949E] mb-1">End (-to)</label>
                    <input
                      type="text"
                      value={endTime}
                      onChange={(e) => setEndTime(e.target.value)}
                      placeholder="HH:MM:SS"
                      className="w-full h-10 px-3 rounded-[7px] bg-[#15171A] border border-[#1F2328] focus:border-[#00E701] focus:outline-none tabular-telemetry text-[12.5px] text-[#F4F6F8] placeholder:text-[#8B949E]"
                    />
                  </div>

                  {/* Quality Selector */}
                  <div className="md:col-span-3">
                    <label className="block text-[11.5px] text-[#8B949E] mb-1">Quality</label>
                    <select
                      value={resolution}
                      onChange={(e) => setResolution(e.target.value as ResolutionId)}
                      aria-label="Stream quality"
                      className="w-full h-10 px-3 rounded-[7px] bg-[#15171A] border border-[#1F2328] focus:border-[#00E701] focus:outline-none tabular-telemetry text-[12.5px] font-semibold text-[#00E701] cursor-pointer"
                    >
                      {RESOLUTIONS.map((r) => (
                        <option key={r.id} value={r.id} className="bg-[#0D0E10] text-[#F4F6F8]">
                          {r.label}
                        </option>
                      ))}
                    </select>
                  </div>

                  {/* Format Segmented Control */}
                  <div className="md:col-span-3">
                    <span className="block text-[11.5px] text-[#8B949E] mb-1">Format</span>
                    <div className="grid grid-cols-3 gap-1.5">
                      {CONTAINERS.map((ext) => {
                        const selected = containerExt === ext;
                        return (
                          <button
                            key={ext}
                            type="button"
                            onClick={() => setContainerExt(ext)}
                            className={`h-10 rounded-[7px] tabular-telemetry text-[12px] font-bold border transition-colors cursor-pointer ${
                              selected
                                ? "bg-[#001603] border-[#00E701] text-[#00E701]"
                                : "bg-[#15171A] border-[#1F2328] text-[#8B949E] hover:border-[#2E343C] hover:text-[#F4F6F8]"
                            }`}
                          >
                            .{ext.toUpperCase()}
                          </button>
                        );
                      })}
                    </div>
                  </div>
                </div>
              </section>

              {/* VOD Metadata & Interactive Trim Panel */}
              {preview.kind === "loading" && (
                <section className="bg-[#0D0E10] border border-[#1F2328] rounded-[7px] p-4 flex items-center justify-between gap-4">
                  <div className="min-w-0">
                    <div className="text-[13px] font-semibold text-[#00E701]">
                      Fetching VOD metadata & HLS variants...
                    </div>
                    <div className="tabular-telemetry text-[11.5px] text-[#8B949E] truncate mt-0.5">
                      {preview.url}
                    </div>
                  </div>
                  <button
                    type="button"
                    onClick={() => {
                      previewSeqRef.current++;
                      setPreview({ kind: "idle" });
                    }}
                    className="h-9 px-3 rounded-[7px] bg-[#15171A] border border-[#1F2328] hover:border-[#2E343C] text-[12px] text-[#8B949E] hover:text-[#F4F6F8] cursor-pointer whitespace-nowrap"
                  >
                    Cancel
                  </button>
                </section>
              )}

              {preview.kind === "error" && (
                <section className="bg-[#0D0E10] border border-[#1F2328] rounded-[7px] p-4 flex items-center justify-between gap-4">
                  <div className="min-w-0">
                    <div className="text-[13px] font-semibold text-[#FBBF24]">Preview unavailable</div>
                    <div className="text-[12px] text-[#8B949E] mt-0.5">{preview.message}</div>
                  </div>
                  <div className="flex items-center gap-2 shrink-0">
                    <button
                      type="button"
                      onClick={() => void fetchPreview(preview.url)}
                      className="h-9 px-3 rounded-[7px] bg-[#15171A] border border-[#1F2328] hover:border-[#2E343C] text-[12px] font-semibold text-[#F4F6F8] cursor-pointer"
                    >
                      Retry
                    </button>
                    <button
                      type="button"
                      onClick={() => setPreview({ kind: "idle" })}
                      aria-label="Dismiss error"
                      className="h-9 w-9 rounded-[7px] flex items-center justify-center text-[#8B949E] hover:text-[#F4F6F8] cursor-pointer"
                    >
                      <X className="w-4 h-4" />
                    </button>
                  </div>
                </section>
              )}

              {preview.kind === "ready" && (
                <VodPreviewPanel
                  meta={preview.meta}
                  startTime={startTime}
                  endTime={endTime}
                  resolution={resolution}
                  containerExt={containerExt}
                  activeHandle={activeTrimHandle}
                  thumbFailed={thumbFailed}
                  onThumbError={() => setThumbFailed(true)}
                  onSelectHandle={setActiveTrimHandle}
                  onApplyTrim={applyTrimBounds}
                  onRefresh={() => void fetchPreview(preview.sourceUrl)}
                  onDismiss={() => setPreview({ kind: "idle" })}
                  onCopyM3u8={() => {
                    navigator.clipboard?.writeText(preview.meta.m3u8Url);
                    flashNotice("Copied resolved M3U8 stream URL.");
                  }}
                />
              )}

              {/* Active Queue */}
              <section className="space-y-2.5">
                <div className="flex items-center gap-2">
                  <h2 className="text-[15px] font-bold text-[#F4F6F8]">Active Queue</h2>
                  {activeDownloads.length > 0 && (
                    <span className="tabular-telemetry text-[12px] font-bold text-[#00E701]">
                      · {activeDownloads.length}
                    </span>
                  )}
                </div>

                {activeDownloads.length === 0 ? (
                  <div className="bg-[#0D0E10] border border-[#1F2328] rounded-[7px] p-4 flex items-center gap-3.5">
                    <div className="w-9 h-9 rounded-[7px] bg-[#15171A] border border-[#1F2328] flex items-center justify-center shrink-0">
                      <Download className="w-4 h-4 text-[#00E701]" />
                    </div>
                    <div>
                      <div className="text-[13px] font-semibold text-[#F4F6F8]">Queue is idle</div>
                      <div className="text-[12px] text-[#8B949E]">
                        Paste any Kick VOD, clip, or direct .m3u8 URL above to extract metadata and download.
                      </div>
                    </div>
                  </div>
                ) : (
                  <div className="space-y-2.5">
                    {activeDownloads.map((item) => (
                      <div
                        key={item.id}
                        className="bg-[#0D0E10] border border-[#1F2328] rounded-[7px] p-4 space-y-2.5"
                      >
                        <div className="flex items-start justify-between gap-3">
                          <div className="min-w-0">
                            <div className="text-[13px] font-semibold text-[#F4F6F8] truncate">
                              {item.title}
                            </div>
                            <div className="tabular-telemetry text-[11.5px] text-[#8B949E] mt-0.5">
                              {item.specs} · {item.statusText}
                            </div>
                          </div>
                          <button
                            type="button"
                            onClick={() => cancelDownload(item.id)}
                            className="h-8 px-3 rounded-[7px] bg-[#15171A] border border-[#1F2328] hover:border-[#F87171] text-[12px] font-semibold text-[#F87171] flex items-center gap-1.5 shrink-0 cursor-pointer"
                          >
                            <Square className="w-3 h-3 fill-current" />
                            <span>Cancel</span>
                          </button>
                        </div>

                        <div className="flex items-center gap-3">
                          <div className="flex-1 h-2 rounded-[4px] bg-[#15171A] border border-[#1F2328] overflow-hidden">
                            <div
                              className="h-full bg-[#00E701] rounded-[3px] transition-all duration-150"
                              style={{ width: `${Math.round(item.progress * 100)}%` }}
                            />
                          </div>
                          <span className="tabular-telemetry text-[12px] font-bold text-[#00E701] w-12 text-right">
                            {(item.progress * 100).toFixed(1)}%
                          </span>
                        </div>
                      </div>
                    ))}
                  </div>
                )}
              </section>

              {/* Recent Downloads */}
              <section className="space-y-2.5">
                <h2 className="text-[15px] font-bold text-[#F4F6F8]">Recent Downloads</h2>
                {completedDownloads.length === 0 ? (
                  <div className="bg-[#0D0E10] border border-[#1F2328] rounded-[7px] p-4">
                    <div className="text-[13px] font-semibold text-[#F4F6F8]">No recent downloads</div>
                    <div className="text-[12px] text-[#8B949E] mt-0.5">
                      Completed VODs and clips from this session will appear here.
                    </div>
                  </div>
                ) : (
                  <div className="space-y-2">
                    {completedDownloads.slice(0, 5).map((item) => (
                      <HistoryRow
                        key={item.id}
                        item={item}
                        onCopyUrl={() => {
                          navigator.clipboard?.writeText(item.m3u8Url || item.url);
                          flashNotice("Copied stream URL.");
                        }}
                      />
                    ))}
                  </div>
                )}
              </section>
            </div>
          )}

          {/* TAB 2: TERMINAL */}
          {tab === "terminal" && (
            <section className="space-y-3">
              <div className="flex items-center justify-between gap-3">
                <div>
                  <h1 className="text-[15px] font-bold text-[#F4F6F8]">Terminal Output</h1>
                  <p className="text-[12px] text-[#8B949E]">
                    Live Kick API extractor diagnostics and segment transfer log.
                  </p>
                </div>
                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    onClick={() => {
                      navigator.clipboard?.writeText(logs.join("\n"));
                      flashNotice("Copied terminal logs.");
                    }}
                    className="h-9 px-3 rounded-[7px] bg-[#15171A] border border-[#1F2328] hover:border-[#2E343C] text-[12px] font-semibold text-[#F4F6F8] flex items-center gap-1.5 cursor-pointer"
                  >
                    <Copy className="w-3.5 h-3.5" />
                    <span>Copy</span>
                  </button>
                  <button
                    type="button"
                    onClick={() => setLogs([])}
                    className="h-9 px-3 rounded-[7px] bg-[#15171A] border border-[#1F2328] hover:border-[#2E343C] text-[12px] font-semibold text-[#8B949E] hover:text-[#F4F6F8] flex items-center gap-1.5 cursor-pointer"
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                    <span>Clear</span>
                  </button>
                </div>
              </div>

              <div className="bg-[#0D0E10] border border-[#1F2328] rounded-[7px] p-4 min-h-[420px] max-h-[68vh] overflow-y-auto tabular-telemetry text-[12px] leading-relaxed space-y-1">
                {logs.length === 0 ? (
                  <div className="text-[#8B949E]">No terminal log entries yet.</div>
                ) : (
                  logs.map((line, i) => {
                    const color = line.includes("error")
                      ? "text-[#F87171]"
                      : line.includes("[done]")
                        ? "text-[#00E701]"
                        : line.includes("[cancel]")
                          ? "text-[#FBBF24]"
                          : "text-[#F4F6F8]";
                    return (
                      <div key={i} className={`${color} break-all`}>
                        {line}
                      </div>
                    );
                  })
                )}
              </div>
            </section>
          )}

          {/* TAB 3: COMPLETED */}
          {tab === "completed" && (
            <section className="space-y-3">
              <div className="flex flex-wrap items-center justify-between gap-3">
                <div className="flex items-center gap-2">
                  <h1 className="text-[15px] font-bold text-[#F4F6F8]">Completed Downloads</h1>
                  <span className="tabular-telemetry text-[12px] font-bold text-[#00E701]">
                    · {completedDownloads.length}
                  </span>
                </div>
                <div className="flex items-center gap-1 p-1 bg-[#0D0E10] border border-[#1F2328] rounded-[7px]">
                  {(["all", "completed", "failed"] as const).map((f) => (
                    <button
                      key={f}
                      type="button"
                      onClick={() => setCompletedFilter(f)}
                      className={`px-3 py-1 rounded-[5px] text-[12px] font-semibold capitalize transition-colors cursor-pointer ${
                        completedFilter === f
                          ? "bg-[#001603] text-[#00E701]"
                          : "text-[#8B949E] hover:text-[#F4F6F8]"
                      }`}
                    >
                      {f === "failed" ? "Failed / Canceled" : f}
                    </button>
                  ))}
                </div>
              </div>

              {filteredCompleted.length === 0 ? (
                <div className="bg-[#0D0E10] border border-[#1F2328] rounded-[7px] p-5 space-y-2">
                  <div className="text-[13px] font-semibold text-[#F4F6F8]">
                    No downloads match this filter
                  </div>
                  <p className="text-[12px] text-[#8B949E]">
                    Start a download from the Downloads tab and completed items will appear here.
                  </p>
                  <button
                    type="button"
                    onClick={() => setTab("downloads")}
                    className="mt-1 h-9 px-3.5 rounded-[7px] bg-[#15171A] border border-[#1F2328] hover:border-[#2E343C] text-[12px] font-semibold text-[#F4F6F8] cursor-pointer"
                  >
                    Go to Downloads
                  </button>
                </div>
              ) : (
                <div className="space-y-2">
                  {filteredCompleted.map((item) => (
                    <HistoryRow
                      key={item.id}
                      item={item}
                      onCopyUrl={() => {
                        navigator.clipboard?.writeText(item.m3u8Url || item.url);
                        flashNotice("Copied stream URL.");
                      }}
                    />
                  ))}
                </div>
              )}
            </section>
          )}

          {/* TAB 4: ABOUT & MULTI-PLATFORM RELEASES */}
          {tab === "about" && (
            <section className="space-y-4">
              <div className="flex items-center gap-3.5">
                <BrandMark size={44} />
                <div>
                  <div className="flex items-center gap-2">
                    <h1 className="text-[17px] font-bold text-[#F4F6F8]">
                      5KD — 5wi&apos;s Kick Downloader
                    </h1>
                    <span className="tabular-telemetry text-[12px] font-bold text-[#00E701]">
                      · v{projectInfo?.desktopVersion ?? "1.0.0"}
                    </span>
                  </div>
                  <p className="text-[12.5px] text-[#8B949E]">
                    Cross-platform Kick.com VOD &amp; clip downloader for Desktop (Rust), Android (Kotlin/Compose), and Web.
                  </p>
                </div>
              </div>

              {/* Multi-Platform Release Matrix */}
              <div className="bg-[#0D0E10] border border-[#1F2328] rounded-[7px] p-4 space-y-3">
                <div className="flex items-center justify-between">
                  <h2 className="text-[14px] font-bold text-[#F4F6F8]">
                    Multi-Platform GitHub Actions Targets
                  </h2>
                  <span className="tabular-telemetry text-[11.5px] text-[#8B949E]">
                    .github/workflows/release.yml
                  </span>
                </div>

                <div className="overflow-x-auto">
                  <table className="w-full text-left border-collapse">
                    <thead>
                      <tr className="border-b border-[#1F2328] text-[11.5px] text-[#8B949E]">
                        <th className="py-2 pr-4 font-semibold">Platform</th>
                        <th className="py-2 pr-4 font-semibold">Architecture</th>
                        <th className="py-2 font-semibold">Release Artifact</th>
                      </tr>
                    </thead>
                    <tbody className="divide-y divide-[#1F2328] text-[12.5px]">
                      {(
                        projectInfo?.workflowPlatforms ?? [
                          { platform: "Windows", arch: "x86_64 (64-bit)", artifact: "5KD-windows-x86_64-setup.exe" },
                          { platform: "Windows", arch: "ARM64", artifact: "5KD-windows-arm64-setup.exe" },
                          { platform: "Linux", arch: "x86_64 (64-bit)", artifact: "5KD-linux-x86_64.tar.gz" },
                          { platform: "macOS", arch: "Apple Silicon (M1–M4)", artifact: "5KD-macos-arm64.tar.gz" },
                          { platform: "macOS", arch: "Intel (x86_64)", artifact: "5KD-macos-x86_64.tar.gz" },
                          { platform: "Android", arch: "Universal (Android 8.0+ / API 26–35)", artifact: "5KD-android-universal.apk" },
                        ]
                      ).map((row, idx) => (
                        <tr key={idx} className="hover:bg-[#15171A] transition-colors">
                          <td className="py-2.5 pr-4 font-semibold text-[#F4F6F8]">{row.platform}</td>
                          <td className="py-2.5 pr-4 text-[#8B949E]">{row.arch}</td>
                          <td className="py-2.5 tabular-telemetry text-[12px] text-[#00E701]">
                            {row.artifact}
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              </div>

              {/* Android Native App Summary */}
              <div className="bg-[#0D0E10] border border-[#1F2328] rounded-[7px] p-4 space-y-2">
                <h2 className="text-[14px] font-bold text-[#F4F6F8]">Android Native Build &amp; APK Compiler</h2>
                <p className="text-[12.5px] text-[#8B949E] leading-relaxed">
                  The native Kotlin + Jetpack Compose Android app in <span className="tabular-telemetry text-[#F4F6F8]">android/</span> runs 8-thread parallel HLS segment downloading, native MediaExtractor/MediaMuxer (.MP4/.M4A) and built-in Matroska (.MKV) remuxing, Share Sheet URL intake, Foreground Service notifications, and SHA-256 verified APK self-updates. Pushing a release tag compiles, signs, verifies with <span className="tabular-telemetry text-[#F4F6F8]">apksigner</span>, and publishes <span className="tabular-telemetry text-[#00E701]">{projectInfo?.androidApkAsset ?? "5KD-android-universal.apk"}</span>.
                </p>
              </div>

              {/* Credits & License */}
              <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
                <div className="bg-[#0D0E10] border border-[#1F2328] rounded-[7px] p-4 space-y-2">
                  <h2 className="text-[14px] font-bold text-[#F4F6F8]">Credits &amp; Acknowledgments</h2>
                  <p className="text-[12.5px] text-[#8B949E]">
                    M3U8 URL extraction logic adapted from kickvod-extractor by mortyobnoxious.
                  </p>
                  <a
                    href="https://github.com/mortyobnoxious/kickvod-extractor"
                    target="_blank"
                    rel="noreferrer"
                    className="inline-flex items-center gap-1.5 tabular-telemetry text-[12px] text-[#00E701] hover:underline"
                  >
                    <span>github.com/mortyobnoxious/kickvod-extractor</span>
                    <ExternalLink className="w-3.5 h-3.5" />
                  </a>
                </div>

                <div className="bg-[#0D0E10] border border-[#1F2328] rounded-[7px] p-4 space-y-2">
                  <div className="flex items-center gap-2">
                    <h2 className="text-[14px] font-bold text-[#F4F6F8]">License</h2>
                    <span className="tabular-telemetry text-[12px] font-bold text-[#00E701]">· GNU GPL-3.0</span>
                  </div>
                  <p className="text-[12.5px] text-[#8B949E]">
                    Free software distributed under the GNU General Public License v3.0.
                  </p>
                  <a
                    href="https://www.gnu.org/licenses/gpl-3.0.en.html"
                    target="_blank"
                    rel="noreferrer"
                    className="inline-flex items-center gap-1.5 tabular-telemetry text-[12px] text-[#00E701] hover:underline"
                  >
                    <span>gnu.org/licenses/gpl-3.0</span>
                    <ExternalLink className="w-3.5 h-3.5" />
                  </a>
                </div>
              </div>
            </section>
          )}
        </div>
      </main>

      {/* Mobile Bottom Navigation Bar */}
      <nav
        aria-label="Mobile navigation"
        className="md:hidden fixed bottom-0 inset-x-0 bg-[#0D0E10] border-t border-[#1F2328] grid grid-cols-4 z-30"
      >
        {(
          [
            { id: "downloads", label: "Downloads", icon: Download },
            { id: "terminal", label: "Terminal", icon: Terminal },
            { id: "completed", label: "Completed", icon: CheckCircle2 },
            { id: "about", label: "About", icon: Info },
          ] as const
        ).map((item) => {
          const Icon = item.icon;
          const active = tab === item.id;
          return (
            <button
              key={item.id}
              type="button"
              onClick={() => setTab(item.id)}
              className={`py-2.5 flex flex-col items-center justify-center gap-1 text-[11px] font-semibold cursor-pointer ${
                active ? "text-[#00E701] bg-[#001603]" : "text-[#8B949E]"
              }`}
            >
              <Icon className="w-4 h-4" />
              <span>{item.label}</span>
            </button>
          );
        })}
      </nav>
    </div>
  );
}

function VodPreviewPanel({
  meta,
  startTime,
  endTime,
  resolution,
  containerExt,
  activeHandle,
  thumbFailed,
  onThumbError,
  onSelectHandle,
  onApplyTrim,
  onRefresh,
  onDismiss,
  onCopyM3u8,
}: {
  meta: ExtractedVodMeta;
  startTime: string;
  endTime: string;
  resolution: ResolutionId;
  containerExt: ContainerExt;
  activeHandle: "start" | "end";
  thumbFailed: boolean;
  onThumbError: () => void;
  onSelectHandle: (h: "start" | "end") => void;
  onApplyTrim: (s: number, e: number, dur: number) => void;
  onRefresh: () => void;
  onDismiss: () => void;
  onCopyM3u8: () => void;
}) {
  const { effectiveSecs, isSliced } = computeEffectiveSlice(meta.durationSecs, startTime, endTime);
  const estBytes = estimateSizeBytes(meta, resolution, startTime, endTime);
  const isDirectMp4 = !meta.m3u8Url.toLowerCase().includes(".m3u8");
  const outExt = effectiveExtension(containerExt, resolution, isDirectMp4);
  const fallback = meta.channelSlug ? `${meta.channelSlug}_VOD` : "Kick_VOD";
  const saveName = `${sanitizeFilename(meta.sessionTitle, fallback)}.${outExt}`;

  const dur = meta.durationSecs && meta.durationSecs > 0.5 ? meta.durationSecs : null;
  const minGap = dur ? (dur > 2 ? 1 : Math.max(0.1, dur * 0.1)) : 1;
  const startS = dur ? Math.max(0, Math.min(parseHmsToSecs(startTime) ?? 0, dur - minGap)) : 0;
  const endS = dur ? Math.max(startS + minGap, Math.min(parseHmsToSecs(endTime) ?? dur, dur)) : 0;
  const leftPct = dur ? (startS / dur) * 100 : 0;
  const rightPct = dur ? (endS / dur) * 100 : 100;

  return (
    <section className="bg-[#0D0E10] border border-[#1F2328] rounded-[7px] p-4 space-y-4">
      <div className="grid grid-cols-1 md:grid-cols-12 gap-4 items-start">
        {/* 16:9 Thumbnail with zero-broken-image fallback */}
        <div className="md:col-span-4 relative aspect-video rounded-[7px] overflow-hidden bg-[#15171A] border border-[#1F2328] flex items-center justify-center">
          {meta.thumbnailUrl && !thumbFailed ? (
            <img
              src={meta.thumbnailUrl}
              alt={meta.sessionTitle}
              referrerPolicy="no-referrer"
              onError={onThumbError}
              className="w-full h-full object-cover"
            />
          ) : (
            <div className="flex flex-col items-center gap-1.5 text-[#8B949E]">
              <Film className="w-7 h-7" />
              <span className="text-[11px]">{meta.channelSlug}</span>
            </div>
          )}
          <div className="absolute bottom-2 right-2 px-1.5 py-0.5 rounded-[4px] bg-black/85 tabular-telemetry text-[11px] font-bold text-[#F4F6F8]">
            {meta.durationFormatted}
          </div>
        </div>

        {/* Metadata Column */}
        <div className="md:col-span-8 min-w-0 space-y-2">
          <div className="flex items-start justify-between gap-2">
            <h3 className="text-[14.5px] font-bold text-[#F4F6F8] leading-snug">
              {meta.sessionTitle}
            </h3>
            <div className="flex items-center gap-1 shrink-0">
              <button
                type="button"
                onClick={onCopyM3u8}
                title="Copy resolved M3U8 URL"
                className="h-8 px-2.5 rounded-[7px] bg-[#15171A] border border-[#1F2328] hover:border-[#2E343C] text-[11.5px] text-[#8B949E] hover:text-[#F4F6F8] flex items-center gap-1 cursor-pointer"
              >
                <Copy className="w-3.5 h-3.5" />
                <span>M3U8</span>
              </button>
              <button
                type="button"
                onClick={onRefresh}
                aria-label="Refresh VOD metadata"
                className="h-8 w-8 rounded-[7px] flex items-center justify-center text-[#8B949E] hover:text-[#F4F6F8] cursor-pointer"
              >
                <RefreshCw className="w-4 h-4" />
              </button>
              <button
                type="button"
                onClick={onDismiss}
                aria-label="Hide VOD preview"
                className="h-8 w-8 rounded-[7px] flex items-center justify-center text-[#8B949E] hover:text-[#F4F6F8] cursor-pointer"
              >
                <X className="w-4 h-4" />
              </button>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-x-2 gap-y-1 text-[12px] text-[#8B949E]">
            <span className="font-bold text-[#00E701]">{meta.channelSlug}</span>
            <span>·</span>
            <span>{meta.isClip ? "Clip" : meta.sourceType === "Direct M3U8 URL" ? "HLS" : "VOD"}</span>
            {meta.category && (
              <>
                <span>·</span>
                <span>{meta.category}</span>
              </>
            )}
            {meta.publishedAt && (
              <>
                <span>·</span>
                <span className="tabular-telemetry">{meta.publishedAt}</span>
              </>
            )}
            {meta.views && (
              <>
                <span>·</span>
                <span className="tabular-telemetry">{formatCommas(meta.views)} views</span>
              </>
            )}
          </div>

          <div className="tabular-telemetry text-[12px] flex flex-wrap items-center gap-x-2 gap-y-1">
            <span className={isSliced ? "text-[#00E701] font-semibold" : "text-[#8B949E]"}>
              {isSliced && effectiveSecs !== null ? `Slice ${formatSecsHms(effectiveSecs)}` : meta.durationFormatted}
            </span>
            <span className="text-[#8B949E]">·</span>
            <span className="text-[#8B949E]">
              {meta.variants.length > 0
                ? meta.variants.slice(0, 5).map((v) => v.label).join(" / ")
                : meta.sourceType}
            </span>
            {estBytes !== null && (
              <>
                <span className="text-[#8B949E]">·</span>
                <span className="text-[#F4F6F8]">Est. ~{formatBytes(estBytes)}</span>
              </>
            )}
          </div>

          <div className="tabular-telemetry text-[11.5px] text-[#8B949E] truncate">
            Saves as: <span className="text-[#F4F6F8]">{saveName}</span>
          </div>
        </div>
      </div>

      {/* Interactive Dual-Handle Trim Seek Bar */}
      {dur !== null && (
        <div className="border-t border-[#1F2328] pt-3.5 space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <span className="text-[13px] font-semibold text-[#F4F6F8]">Trim Range</span>
            <div className="flex items-center gap-2">
              <button
                type="button"
                onClick={() => onSelectHandle("start")}
                className={`px-2.5 py-1 rounded-[7px] tabular-telemetry text-[12px] font-semibold border cursor-pointer ${
                  activeHandle === "start"
                    ? "bg-[#15171A] border-[#00E701] text-[#F4F6F8]"
                    : "bg-[#15171A] border-[#1F2328] text-[#8B949E]"
                }`}
              >
                {formatSecsHms(startS)}
              </button>
              <span className="tabular-telemetry text-[#8B949E]">→</span>
              <button
                type="button"
                onClick={() => onSelectHandle("end")}
                className={`px-2.5 py-1 rounded-[7px] tabular-telemetry text-[12px] font-semibold border cursor-pointer ${
                  activeHandle === "end"
                    ? "bg-[#15171A] border-[#00E701] text-[#F4F6F8]"
                    : "bg-[#15171A] border-[#1F2328] text-[#8B949E]"
                }`}
              >
                {formatSecsHms(endS)}
              </button>
            </div>
          </div>

          <div className="relative h-6 flex items-center">
            <div className="w-full h-2 rounded-[4px] bg-[#15171A] border border-[#1F2328] relative overflow-hidden">
              <div
                className="absolute top-0 bottom-0 bg-[#00E701]"
                style={{ left: `${leftPct}%`, width: `${Math.max(0.5, rightPct - leftPct)}%` }}
              />
            </div>
            <input
              type="range"
              min={0}
              max={dur}
              step={1}
              value={startS}
              aria-label="Trim start time"
              onChange={(e) => {
                onSelectHandle("start");
                onApplyTrim(Number(e.target.value), endS, dur);
              }}
              className="trim-slider absolute inset-0 w-full h-full"
            />
            <input
              type="range"
              min={0}
              max={dur}
              step={1}
              value={endS}
              aria-label="Trim end time"
              onChange={(e) => {
                onSelectHandle("end");
                onApplyTrim(startS, Number(e.target.value), dur);
              }}
              className="trim-slider absolute inset-0 w-full h-full"
            />
          </div>

          <div className="flex flex-wrap items-center justify-between gap-2">
            <span className="text-[11.5px] text-[#8B949E]">
              Nudge {activeHandle === "start" ? "Start" : "End"} handle
            </span>
            <div className="flex items-center gap-1.5">
              {[-10, -1, 1, 10].map((delta) => (
                <button
                  key={delta}
                  type="button"
                  onClick={() => {
                    if (activeHandle === "start") onApplyTrim(startS + delta, endS, dur);
                    else onApplyTrim(startS, endS + delta, dur);
                  }}
                  className="h-8 px-2.5 rounded-[6px] bg-[#15171A] border border-[#1F2328] hover:border-[#2E343C] tabular-telemetry text-[11.5px] font-semibold text-[#F4F6F8] cursor-pointer"
                >
                  {delta > 0 ? `+${delta}s` : `${delta}s`}
                </button>
              ))}
            </div>
          </div>
        </div>
      )}
    </section>
  );
}

function HistoryRow({
  item,
  onCopyUrl,
}: {
  item: DownloadItem;
  onCopyUrl: () => void;
}) {
  const statusColor =
    item.status === "completed"
      ? "text-[#00E701]"
      : item.status === "canceled"
        ? "text-[#FBBF24]"
        : "text-[#F87171]";
  const statusLabel =
    item.status === "completed"
      ? "Completed"
      : item.status === "canceled"
        ? "Canceled"
        : "Failed";

  return (
    <div className="bg-[#0D0E10] border border-[#1F2328] rounded-[7px] px-4 py-3 flex flex-col sm:flex-row sm:items-center justify-between gap-2.5">
      <div className="min-w-0">
        <div className="text-[13px] font-semibold text-[#F4F6F8] truncate">{item.title}</div>
        <div className="tabular-telemetry text-[11.5px] text-[#8B949E] flex flex-wrap items-center gap-x-2 mt-0.5">
          <span className={`font-bold ${statusColor}`}>{statusLabel}</span>
          <span>·</span>
          <span>{item.specs}</span>
          <span>·</span>
          <span className="truncate">{item.statusText}</span>
        </div>
      </div>

      <button
        type="button"
        onClick={onCopyUrl}
        className="h-8 px-3 rounded-[7px] bg-[#15171A] border border-[#1F2328] hover:border-[#2E343C] text-[12px] font-semibold text-[#F4F6F8] flex items-center gap-1.5 shrink-0 self-start sm:self-center cursor-pointer"
      >
        <Copy className="w-3.5 h-3.5" />
        <span>Copy URL</span>
      </button>
    </div>
  );
}
