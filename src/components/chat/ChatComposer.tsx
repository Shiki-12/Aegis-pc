import { useEffect, useRef } from "react";
import {
  Activity,
  AlertTriangle,
  ArrowUp,
  Cpu,
  FileText,
  Film,
  Loader2,
  Paperclip,
  Server,
  Square,
  X,
} from "lucide-react";
import { useI18n } from "../../i18n/I18nContext";
import type { ChatAttachmentInput } from "../../types/agent";
import {
  ACCEPT_ATTACHMENTS_ATTR,
  formatDuration,
  formatFileSize,
} from "../../utils/chatAttachments";

interface ChatComposerProps {
  value: string;
  onChange: (next: string) => void;
  sending: boolean;
  aiModeLabel: string;
  isFleetServer: boolean;
  attached: { telemetry: boolean; hardware: boolean; fleet: boolean };
  onToggleAttach: (key: "telemetry" | "hardware" | "fleet") => void;
  attachments: ChatAttachmentInput[];
  processingFiles: boolean;
  onFilesSelected: (files: FileList | File[]) => void;
  onRemoveAttachment: (id: string) => void;
  onSend: () => void;
  onStop: () => void;
}

export function ChatComposer({
  value,
  onChange,
  sending,
  aiModeLabel,
  isFleetServer,
  attached,
  onToggleAttach,
  attachments,
  processingFiles,
  onFilesSelected,
  onRemoveAttachment,
  onSend,
  onStop,
}: ChatComposerProps) {
  const { t } = useI18n();
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);
  const fileInputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    const el = textareaRef.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 148)}px`;
  }, [value]);

  const canSend = !sending && !processingFiles && (Boolean(value.trim()) || attachments.length > 0);

  const handleKeyDown = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      if (canSend) {
        onSend();
      }
    }
  };

  const handlePaste = (e: React.ClipboardEvent<HTMLTextAreaElement>) => {
    const items = e.clipboardData?.items;
    if (!items) return;
    const files: File[] = [];
    for (let i = 0; i < items.length; i += 1) {
      const item = items[i];
      if (item.kind === "file") {
        const f = item.getAsFile();
        if (f) files.push(f);
      }
    }
    if (files.length > 0) {
      e.preventDefault();
      onFilesSelected(files);
    }
  };

  return (
    <div className="mx-auto w-full max-w-[780px] shrink-0 pt-2">
      <div className="aegis-card rounded-2xl p-2.5">
        {/* Hidden Multi-File Input */}
        <input
          ref={fileInputRef}
          type="file"
          multiple
          hidden
          accept={ACCEPT_ATTACHMENTS_ATTR}
          onChange={(e) => {
            if (e.target.files && e.target.files.length > 0) {
              onFilesSelected(e.target.files);
            }
            e.target.value = "";
          }}
        />

        {/* Optional Context Attachment Chips */}
        <div className="mb-1.5 flex flex-wrap items-center gap-1.5 px-1">
          <button
            type="button"
            onClick={() => onToggleAttach("telemetry")}
            className={`inline-flex items-center gap-1 rounded-full px-2.5 py-0.5 text-[10.5px] font-semibold transition ${
              attached.telemetry
                ? "bg-[#141416] text-white"
                : "aegis-subtle-surface aegis-text-secondary hover:opacity-85"
            }`}
          >
            <Activity className="h-3 w-3" />
            {t.chat.attachTelemetry}
          </button>
          <button
            type="button"
            onClick={() => onToggleAttach("hardware")}
            className={`inline-flex items-center gap-1 rounded-full px-2.5 py-0.5 text-[10.5px] font-semibold transition ${
              attached.hardware
                ? "bg-[#141416] text-white"
                : "aegis-subtle-surface aegis-text-secondary hover:opacity-85"
            }`}
          >
            <Cpu className="h-3 w-3" />
            {t.chat.attachHardware}
          </button>
          {isFleetServer && (
            <button
              type="button"
              onClick={() => onToggleAttach("fleet")}
              className={`inline-flex items-center gap-1 rounded-full px-2.5 py-0.5 text-[10.5px] font-semibold transition ${
                attached.fleet
                  ? "bg-[#141416] text-white"
                  : "aegis-subtle-surface aegis-text-secondary hover:opacity-85"
              }`}
            >
              <Server className="h-3 w-3" />
              {t.chat.attachFleet}
            </button>
          )}
          {processingFiles && (
            <span className="aegis-subtle-surface aegis-text-secondary inline-flex items-center gap-1.5 rounded-full px-2.5 py-0.5 text-[10.5px] font-medium">
              <Loader2 className="h-3 w-3 animate-spin" />
              {t.chat.processingFiles}
            </span>
          )}
        </div>

        {/* Queued Multimodal Attachments Strip */}
        {attachments.length > 0 && (
          <div className="mb-2 flex flex-wrap gap-2 px-1">
            {attachments.map((att) => (
              <div
                key={att.id}
                className="aegis-subtle-surface group relative flex max-w-[230px] items-center gap-2 rounded-xl border border-black/10 p-1.5 pr-7 dark:border-white/10"
              >
                {att.kind === "image" && att.previewDataUrl ? (
                  <img
                    src={att.previewDataUrl}
                    alt={att.fileName}
                    className="h-9 w-9 shrink-0 rounded-lg object-cover"
                  />
                ) : att.kind === "video" ? (
                  <div className="relative h-9 w-11 shrink-0 overflow-hidden rounded-lg bg-zinc-900">
                    {att.previewDataUrl ? (
                      <img
                        src={att.previewDataUrl}
                        alt={att.fileName}
                        className="h-full w-full object-cover opacity-80"
                      />
                    ) : (
                      <div className="flex h-full w-full items-center justify-center text-white/70">
                        <Film className="h-4 w-4" />
                      </div>
                    )}
                    <span className="absolute right-0.5 bottom-0.5 rounded bg-black/75 px-1 text-[8px] font-semibold text-white">
                      {formatDuration(att.durationSecs) || `${att.mediaDataUrls.length}f`}
                    </span>
                  </div>
                ) : (
                  <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg bg-[#141416] text-white">
                    <FileText className="h-4 w-4" />
                  </div>
                )}

                <div className="min-w-0 flex-1">
                  <p className="aegis-text-primary truncate text-[11px] font-semibold">
                    {att.fileName}
                  </p>
                  <div className="aegis-text-muted flex items-center gap-1.5 text-[9.5px]">
                    <span>{formatFileSize(att.sizeBytes)}</span>
                    {att.kind === "video" && (
                      <span>
                        • {att.mediaDataUrls.length} {t.chat.framesLabel}
                      </span>
                    )}
                    {att.warning === "scanned_pdf" && (
                      <span className="inline-flex items-center gap-0.5 font-semibold text-amber-500">
                        <AlertTriangle className="h-2.5 w-2.5" />
                        {t.chat.scannedPdfWarning}
                      </span>
                    )}
                  </div>
                </div>

                <button
                  type="button"
                  onClick={() => onRemoveAttachment(att.id)}
                  title={t.chat.removeAttachment}
                  aria-label={t.chat.removeAttachment}
                  className="aegis-text-secondary absolute top-1 right-1 flex h-5 w-5 items-center justify-center rounded-full bg-black/10 transition hover:bg-black/25 dark:bg-white/10 dark:hover:bg-white/20"
                >
                  <X className="h-3 w-3" />
                </button>
              </div>
            ))}
          </div>
        )}

        <div className="flex items-end gap-1.5">
          <button
            type="button"
            disabled={sending || processingFiles}
            onClick={() => fileInputRef.current?.click()}
            title={t.chat.attachFileTooltip}
            aria-label={t.chat.attachFileTooltip}
            className="aegis-text-secondary flex h-9 w-9 shrink-0 items-center justify-center rounded-xl transition hover:bg-black/5 hover:opacity-100 disabled:opacity-35 dark:hover:bg-white/10"
          >
            <Paperclip className="h-4 w-4" />
          </button>

          <textarea
            ref={textareaRef}
            rows={1}
            value={value}
            onChange={(e) => onChange(e.target.value)}
            onKeyDown={handleKeyDown}
            onPaste={handlePaste}
            placeholder={t.chat.composerPlaceholder}
            className="aegis-text-primary max-h-36 min-h-[38px] w-full resize-none bg-transparent px-1.5 py-2 text-[14.5px] leading-[1.6] tracking-[-0.006em] outline-none placeholder:text-zinc-400"
          />

          {sending ? (
            <button
              type="button"
              onClick={onStop}
              title={t.chat.stopBtn}
              aria-label={t.chat.stopBtn}
              className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-rose-600 text-white transition hover:bg-rose-500"
            >
              <Square className="h-3.5 w-3.5 fill-current" />
            </button>
          ) : (
            <button
              type="button"
              disabled={!canSend}
              onClick={onSend}
              title={t.chat.sendBtn}
              aria-label={t.chat.sendBtn}
              className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-[#141416] text-white transition hover:bg-zinc-800 disabled:cursor-not-allowed disabled:opacity-35"
            >
              <ArrowUp className="h-4 w-4" />
            </button>
          )}
        </div>
      </div>

      <div className="mt-1.5 flex items-center justify-between px-2 text-[10px]">
        <span className="aegis-text-muted">{t.chat.composerHint}</span>
        <span className="aegis-text-muted font-medium">{aiModeLabel}</span>
      </div>
    </div>
  );
}
