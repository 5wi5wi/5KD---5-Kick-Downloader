export type AppTab = "downloads" | "terminal" | "completed" | "about";

export type ResolutionId =
  | "1080p60"
  | "1080p"
  | "720p60"
  | "720p"
  | "480p"
  | "360p"
  | "audio";

export interface ResolutionOption {
  id: ResolutionId;
  label: string;
  shortLabel: string;
  maxHeight: number | null;
  maxFps: number | null;
  fallbackBps: number;
}

export const RESOLUTIONS: ResolutionOption[] = [
  { id: "1080p60", label: "1080p60 (Source)", shortLabel: "1080p60", maxHeight: null, maxFps: null, fallbackBps: 6_500_000 },
  { id: "1080p", label: "1080p30", shortLabel: "1080p", maxHeight: 1080, maxFps: 35, fallbackBps: 4_500_000 },
  { id: "720p60", label: "720p60", shortLabel: "720p60", maxHeight: 720, maxFps: null, fallbackBps: 3_600_000 },
  { id: "720p", label: "720p30", shortLabel: "720p", maxHeight: 720, maxFps: 35, fallbackBps: 2_600_000 },
  { id: "480p", label: "480p", shortLabel: "480p", maxHeight: 480, maxFps: null, fallbackBps: 1_400_000 },
  { id: "360p", label: "360p", shortLabel: "360p", maxHeight: 360, maxFps: null, fallbackBps: 850_000 },
  { id: "audio", label: "Audio only", shortLabel: "Audio", maxHeight: null, maxFps: null, fallbackBps: 160_000 },
];

export type ContainerExt = "mp4" | "mkv" | "ts";

export interface StreamVariantMeta {
  label: string;
  height: number;
  fps: number | null;
  bandwidthBps: number;
  uri: string;
}

export interface ExtractedVodMeta {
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

export type PreviewState =
  | { kind: "idle" }
  | { kind: "loading"; url: string }
  | { kind: "ready"; sourceUrl: string; meta: ExtractedVodMeta }
  | { kind: "error"; url: string; message: string };

export type DownloadStatus = "active" | "completed" | "failed" | "canceled";

export interface DownloadItem {
  id: number;
  title: string;
  url: string;
  m3u8Url: string;
  fileName: string;
  specs: string;
  progress: number;
  bytesLoaded: number;
  bytesTotal: number | null;
  speedBps: number;
  statusText: string;
  status: DownloadStatus;
  createdAt: string;
}

export interface ProjectInfo {
  desktopVersion: string;
  androidMinSdk: number;
  androidTargetSdk: number;
  androidApkAsset: string;
  workflowPlatforms: Array<{
    platform: string;
    arch: string;
    artifact: string;
  }>;
}
