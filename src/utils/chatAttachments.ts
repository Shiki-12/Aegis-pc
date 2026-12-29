import { agentBridge } from "../services/agentBridge";
import type { ChatAttachmentInput, ChatAttachmentKind, ChatAttachmentMeta } from "../types/agent";

export const MAX_ATTACHMENTS = 4;
export const MAX_TOTAL_MEDIA_BYTES = 4 * 1024 * 1024;
export const MAX_IMAGE_FILE_BYTES = 20 * 1024 * 1024;
export const MAX_VIDEO_FILE_BYTES = 100 * 1024 * 1024;
export const MAX_DOC_FILE_BYTES = 20 * 1024 * 1024;

const IMAGE_EXTENSIONS = new Set(["png", "jpg", "jpeg", "webp", "bmp", "gif"]);
const VIDEO_EXTENSIONS = new Set(["mp4", "webm", "mov", "m4v", "mkv"]);
const DOC_EXTENSIONS = new Set([
  "pdf",
  "docx",
  "xlsx",
  "xls",
  "ods",
  "csv",
  "tsv",
  "md",
  "markdown",
  "txt",
  "log",
  "json",
  "yml",
  "yaml",
  "xml",
  "ini",
  "cfg",
  "toml",
  "rs",
  "ts",
  "tsx",
  "js",
  "jsx",
  "py",
  "html",
  "css",
  "sql",
]);

export const ACCEPT_ATTACHMENTS_ATTR = [
  "image/*",
  "video/*",
  ...Array.from(DOC_EXTENSIONS).map((ext) => `.${ext}`),
].join(",");

function getExtension(fileName: string): string {
  const parts = fileName.split(".");
  return parts.length > 1 ? parts.pop()!.toLowerCase() : "";
}

export function classifyFile(file: File): ChatAttachmentKind | null {
  const ext = getExtension(file.name);
  if (file.type.startsWith("image/") || IMAGE_EXTENSIONS.has(ext)) {
    return "image";
  }
  if (file.type.startsWith("video/") || VIDEO_EXTENSIONS.has(ext)) {
    return "video";
  }
  if (DOC_EXTENSIONS.has(ext)) {
    return "document";
  }
  return null;
}

export function formatFileSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export function formatDuration(secs?: number | null): string {
  if (!secs || !Number.isFinite(secs) || secs <= 0) return "";
  const total = Math.round(secs);
  const m = Math.floor(total / 60);
  const s = total % 60;
  return `${m}:${String(s).padStart(2, "0")}`;
}

function makeAttachmentId(): string {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
    return `att-${crypto.randomUUID().slice(0, 12)}`;
  }
  return `att-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;
}

function estimateDataUrlBytes(url: string): number {
  const comma = url.indexOf(",");
  const b64Len = comma >= 0 ? url.length - comma - 1 : url.length;
  return Math.floor((b64Len * 3) / 4);
}

export function estimateMediaBytes(items: ChatAttachmentInput[]): number {
  let total = 0;
  for (const item of items) {
    for (const url of item.mediaDataUrls) {
      total += estimateDataUrlBytes(url);
    }
  }
  return total;
}

export function toAttachmentMeta(item: ChatAttachmentInput): ChatAttachmentMeta {
  return {
    id: item.id,
    kind: item.kind,
    fileName: item.fileName,
    mimeType: item.mimeType,
    sizeBytes: item.sizeBytes,
    previewDataUrl: item.previewDataUrl ?? null,
    keyframePreviews: item.keyframePreviews ?? [],
    extractedPreview: item.extractedPreview ?? null,
    warning: item.warning ?? null,
    durationSecs: item.durationSecs ?? null,
    keyframeCount: item.kind === "video" ? item.mediaDataUrls.length : 0,
  };
}

function arrayBufferToBase64(buffer: ArrayBuffer): string {
  const bytes = new Uint8Array(buffer);
  const chunkSize = 0x8000;
  const parts: string[] = [];
  for (let i = 0; i < bytes.length; i += chunkSize) {
    const slice = bytes.subarray(i, i + chunkSize);
    parts.push(String.fromCharCode(...slice));
  }
  return btoa(parts.join(""));
}

function drawResizedJpeg(
  source: CanvasImageSource,
  srcWidth: number,
  srcHeight: number,
  maxEdge: number,
  quality: number,
): string {
  const scale = Math.min(1, maxEdge / Math.max(srcWidth, srcHeight, 1));
  const width = Math.max(1, Math.round(srcWidth * scale));
  const height = Math.max(1, Math.round(srcHeight * scale));
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext("2d");
  if (!ctx) {
    throw new Error("Canvas 2D context is unavailable.");
  }
  ctx.fillStyle = "#000000";
  ctx.fillRect(0, 0, width, height);
  ctx.drawImage(source, 0, 0, width, height);
  return canvas.toDataURL("image/jpeg", quality);
}

function loadImageElement(objectUrl: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error("Could not decode image file."));
    img.src = objectUrl;
  });
}

export async function compressImageFile(file: File): Promise<ChatAttachmentInput> {
  if (file.size > MAX_IMAGE_FILE_BYTES) {
    throw new Error("IMAGE_TOO_LARGE");
  }
  const objectUrl = URL.createObjectURL(file);
  try {
    const img = await loadImageElement(objectUrl);
    const fullUrl = drawResizedJpeg(img, img.naturalWidth, img.naturalHeight, 1280, 0.82);
    let thumbUrl = drawResizedJpeg(img, img.naturalWidth, img.naturalHeight, 240, 0.62);
    if (thumbUrl.length > 48_000) {
      thumbUrl = drawResizedJpeg(img, img.naturalWidth, img.naturalHeight, 180, 0.45);
    }

    const fileName = file.name && file.name.trim() ? file.name : `screenshot-${Date.now()}.jpg`;
    return {
      id: makeAttachmentId(),
      kind: "image",
      fileName,
      mimeType: "image/jpeg",
      sizeBytes: file.size,
      previewDataUrl: thumbUrl,
      mediaDataUrls: [fullUrl],
      keyframePreviews: [],
    };
  } finally {
    URL.revokeObjectURL(objectUrl);
  }
}

function waitForVideoEvent(
  video: HTMLVideoElement,
  eventName: "loadedmetadata" | "seeked",
  timeoutMs = 8000,
): Promise<void> {
  return new Promise((resolve, reject) => {
    let settled = false;
    const timer = window.setTimeout(() => {
      if (settled) return;
      settled = true;
      cleanup();
      reject(new Error("VIDEO_CODEC_ERROR"));
    }, timeoutMs);

    const onOk = () => {
      if (settled) return;
      settled = true;
      cleanup();
      resolve();
    };

    const onErr = () => {
      if (settled) return;
      settled = true;
      cleanup();
      reject(new Error("VIDEO_CODEC_ERROR"));
    };

    const cleanup = () => {
      window.clearTimeout(timer);
      video.removeEventListener(eventName, onOk);
      video.removeEventListener("error", onErr);
    };

    video.addEventListener(eventName, onOk, { once: true });
    video.addEventListener("error", onErr, { once: true });
  });
}

export async function extractVideoKeyframes(file: File): Promise<ChatAttachmentInput> {
  if (file.size > MAX_VIDEO_FILE_BYTES) {
    throw new Error("VIDEO_TOO_LARGE");
  }
  const objectUrl = URL.createObjectURL(file);
  const video = document.createElement("video");
  video.muted = true;
  video.playsInline = true;
  video.preload = "metadata";

  try {
    const metadataReady = waitForVideoEvent(video, "loadedmetadata", 10_000);
    video.src = objectUrl;
    video.load();
    await metadataReady;

    const duration = video.duration;
    if (!Number.isFinite(duration) || duration <= 0 || video.videoWidth <= 0 || video.videoHeight <= 0) {
      throw new Error("VIDEO_CODEC_ERROR");
    }

    const ratios =
      duration > 30 ? [0.08, 0.24, 0.4, 0.58, 0.75, 0.9] : [0.1, 0.35, 0.65, 0.9];
    const mediaDataUrls: string[] = [];
    const keyframePreviews: string[] = [];

    for (const ratio of ratios) {
      const targetTime = Math.min(Math.max(duration * ratio, 0.05), Math.max(duration - 0.05, 0.05));
      const seekReady = waitForVideoEvent(video, "seeked", 6000);
      video.currentTime = targetTime;
      await seekReady;

      mediaDataUrls.push(
        drawResizedJpeg(video, video.videoWidth, video.videoHeight, 768, 0.75),
      );
      let thumb = drawResizedJpeg(video, video.videoWidth, video.videoHeight, 180, 0.52);
      if (thumb.length > 26_000) {
        thumb = drawResizedJpeg(video, video.videoWidth, video.videoHeight, 140, 0.4);
      }
      keyframePreviews.push(thumb);
    }

    return {
      id: makeAttachmentId(),
      kind: "video",
      fileName: file.name || `video-${Date.now()}.mp4`,
      mimeType: file.type || "video/mp4",
      sizeBytes: file.size,
      previewDataUrl: keyframePreviews[0] ?? null,
      mediaDataUrls,
      keyframePreviews,
      durationSecs: duration,
    };
  } finally {
    video.pause();
    video.removeAttribute("src");
    video.load();
    URL.revokeObjectURL(objectUrl);
  }
}

export async function processDocumentFile(file: File): Promise<ChatAttachmentInput> {
  if (file.size > MAX_DOC_FILE_BYTES) {
    throw new Error("DOC_TOO_LARGE");
  }
  const buffer = await file.arrayBuffer();
  const base64 = arrayBufferToBase64(buffer);
  const extracted = await agentBridge.extractChatDocument(file.name, base64);
  return {
    id: makeAttachmentId(),
    kind: "document",
    fileName: extracted.fileName,
    mimeType: file.type || "application/octet-stream",
    sizeBytes: extracted.sizeBytes,
    previewDataUrl: null,
    mediaDataUrls: [],
    keyframePreviews: [],
    extractedText: extracted.text,
    extractedPreview: extracted.preview,
    warning: extracted.warning ?? null,
  };
}

export async function prepareChatAttachment(file: File): Promise<ChatAttachmentInput> {
  const kind = classifyFile(file);
  if (!kind) {
    throw new Error("UNSUPPORTED_FILE");
  }
  if (kind === "image") {
    return await compressImageFile(file);
  }
  if (kind === "video") {
    return await extractVideoKeyframes(file);
  }
  return await processDocumentFile(file);
}
