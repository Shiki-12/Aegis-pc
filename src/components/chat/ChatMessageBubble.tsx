import { useEffect, useState } from "react";
import {
  AlertTriangle,
  ChevronDown,
  ChevronUp,
  FileText,
  Film,
  X,
} from "lucide-react";
import { formatMessage } from "../../i18n/format";
import { useI18n } from "../../i18n/I18nContext";
import type { ChatAttachmentMeta, ChatMessage } from "../../types/agent";
import { formatDuration, formatFileSize } from "../../utils/chatAttachments";
import { AegisLogo } from "../AegisLogo";
import { InlineActionPlanCard } from "./InlineActionPlanCard";
import { InlineToolCallTrace } from "./InlineToolCallTrace";
import { MarkdownContent } from "./MarkdownContent";

interface ChatMessageBubbleProps {
  message: ChatMessage;
  busyPlanId: string | null;
  onApprovePlan: (messageId: string, planId: string, selectedItemIds: string[]) => void;
  onRejectPlan: (messageId: string, planId: string) => void;
  onOpenRollback: () => void;
}

function AttachmentVideoItem({
  att,
  onOpenLightbox,
}: {
  att: ChatAttachmentMeta;
  onOpenLightbox: (src: string, caption: string) => void;
}) {
  const { t } = useI18n();
  const [expanded, setExpanded] = useState(false);
  const frames = att.keyframePreviews ?? [];
  const count = att.keyframeCount || frames.length;

  return (
    <div className="rounded-xl border border-white/15 bg-white/10 p-2">
      <div className="flex items-center justify-between gap-2">
        <div className="flex min-w-0 items-center gap-2">
          <div className="flex h-7 w-7 shrink-0 items-center justify-center rounded-lg bg-white/15">
            <Film className="h-3.5 w-3.5 text-white" />
          </div>
          <div className="min-w-0">
            <p className="truncate text-[11.5px] font-semibold text-white">{att.fileName}</p>
            <p className="text-[10px] text-white/65">
              {formatFileSize(att.sizeBytes)}
              {att.durationSecs ? ` • ${formatDuration(att.durationSecs)}` : ""}
              {count > 0 ? ` • ${count} ${t.chat.framesLabel}` : ""}
            </p>
          </div>
        </div>
        {frames.length > 0 && (
          <button
            type="button"
            onClick={() => setExpanded((v) => !v)}
            className="inline-flex shrink-0 items-center gap-1 rounded-full bg-white/15 px-2 py-0.5 text-[10px] font-medium text-white transition hover:bg-white/25"
          >
            {expanded ? (
              <>
                <ChevronUp className="h-3 w-3" />
                {t.chat.hideKeyframes}
              </>
            ) : (
              <>
                <ChevronDown className="h-3 w-3" />
                {t.chat.toggleKeyframes}
              </>
            )}
          </button>
        )}
      </div>

      {expanded && frames.length > 0 && (
        <div className="mt-2 grid grid-cols-3 gap-1.5 sm:grid-cols-4">
          {frames.map((frame, idx) => (
            <button
              key={`${att.id}-f-${idx}`}
              type="button"
              onClick={() =>
                onOpenLightbox(
                  frame,
                  formatMessage(t.chat.frameCaption, {
                    name: att.fileName,
                    index: idx + 1,
                  }),
                )
              }
              className="overflow-hidden rounded-lg border border-white/15 transition hover:opacity-90"
            >
              <img
                src={frame}
                alt={formatMessage(t.chat.frameAlt, {
                  name: att.fileName,
                  index: idx + 1,
                })}
                className="h-14 w-full object-cover"
              />
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

export function ChatMessageBubble({
  message,
  busyPlanId,
  onApprovePlan,
  onRejectPlan,
  onOpenRollback,
}: ChatMessageBubbleProps) {
  const { t } = useI18n();
  const [lightbox, setLightbox] = useState<{ src: string; caption: string } | null>(null);
  const isUser = message.role === "user";

  useEffect(() => {
    if (!lightbox) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") setLightbox(null);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [lightbox]);

  if (isUser) {
    const attachments = message.attachments ?? [];
    const photos = attachments.filter((a) => a.kind === "image" && a.previewDataUrl);
    const videos = attachments.filter((a) => a.kind === "video");
    const docs = attachments.filter((a) => a.kind !== "image" && a.kind !== "video");

    return (
      <>
        <div className="flex justify-end">
          <div className="max-w-[78%] rounded-2xl bg-[#141416] px-4 py-2.5 text-[13px] leading-relaxed text-white shadow-xs">
            {attachments.length > 0 && (
              <div className={`flex flex-col gap-2 ${message.content.trim() ? "mb-2" : ""}`}>
                {photos.length > 0 && (
                  <div className="flex flex-wrap gap-2">
                    {photos.map((att) => (
                      <button
                        key={att.id}
                        type="button"
                        onClick={() =>
                          att.previewDataUrl &&
                          setLightbox({ src: att.previewDataUrl, caption: att.fileName })
                        }
                        className="group relative overflow-hidden rounded-xl border border-white/15 transition hover:opacity-90"
                      >
                        <img
                          src={att.previewDataUrl!}
                          alt={att.fileName}
                          className="h-24 max-w-[180px] object-cover"
                        />
                        <span className="absolute inset-x-0 bottom-0 truncate bg-black/60 px-1.5 py-0.5 text-[9.5px] text-white/90">
                          {att.fileName}
                        </span>
                      </button>
                    ))}
                  </div>
                )}

                {videos.map((att) => (
                  <AttachmentVideoItem
                    key={att.id}
                    att={att}
                    onOpenLightbox={(src, caption) => setLightbox({ src, caption })}
                  />
                ))}

                {docs.length > 0 && (
                  <div className="flex flex-wrap gap-1.5">
                    {docs.map((att) => (
                      <div
                        key={att.id}
                        title={att.extractedPreview || att.fileName}
                        className="inline-flex max-w-full items-center gap-2 rounded-xl border border-white/15 bg-white/10 px-2.5 py-1.5"
                      >
                        <FileText className="h-3.5 w-3.5 shrink-0 text-white/85" />
                        <div className="min-w-0">
                          <p className="truncate text-[11px] font-semibold text-white">
                            {att.fileName}
                          </p>
                          <div className="flex items-center gap-1.5 text-[9.5px] text-white/65">
                            <span>{formatFileSize(att.sizeBytes)}</span>
                            {att.warning === "scanned_pdf" && (
                              <span className="inline-flex items-center gap-0.5 font-semibold text-amber-300">
                                <AlertTriangle className="h-2.5 w-2.5" />
                                {t.chat.scannedPdfWarning}
                              </span>
                            )}
                          </div>
                        </div>
                      </div>
                    ))}
                  </div>
                )}
              </div>
            )}

            {message.content.trim() && (
              <p className="whitespace-pre-wrap break-words">{message.content}</p>
            )}
          </div>
        </div>

        {/* Photo / Keyframe Lightbox Modal */}
        {lightbox && (
          <div
            role="dialog"
            aria-modal="true"
            onClick={() => setLightbox(null)}
            className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-6 backdrop-blur-md"
          >
            <div
              onClick={(e) => e.stopPropagation()}
              className="relative flex max-h-[88vh] max-w-[88vw] flex-col items-center gap-3 rounded-2xl border border-white/15 bg-zinc-950/90 p-3 shadow-2xl"
            >
              <button
                type="button"
                onClick={() => setLightbox(null)}
                title={t.chat.closeLightbox}
                aria-label={t.chat.closeLightbox}
                className="absolute top-3 right-3 flex h-8 w-8 items-center justify-center rounded-full bg-black/60 text-white transition hover:bg-black/80"
              >
                <X className="h-4 w-4" />
              </button>
              <img
                src={lightbox.src}
                alt={lightbox.caption}
                className="max-h-[76vh] max-w-[82vw] rounded-xl object-contain"
              />
              <p className="truncate px-2 text-xs font-medium text-white/85">{lightbox.caption}</p>
            </div>
          </div>
        )}
      </>
    );
  }

  return (
    <div className="flex items-start gap-3">
      <AegisLogo size={28} className="mt-0.5 shadow-xs" />
      <div className="min-w-0 flex-1">
        {message.toolCalls.length > 0 && <InlineToolCallTrace calls={message.toolCalls} />}
        <MarkdownContent text={message.content} />
        {message.actionPlan && (
          <InlineActionPlanCard
            card={message.actionPlan}
            busy={busyPlanId === message.actionPlan.plan.id}
            onApprove={(selectedIds) =>
              onApprovePlan(message.id, message.actionPlan!.plan.id, selectedIds)
            }
            onReject={() => onRejectPlan(message.id, message.actionPlan!.plan.id)}
            onOpenRollback={onOpenRollback}
          />
        )}
      </div>
    </div>
  );
}
