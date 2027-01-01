import { useCallback, useEffect, useRef, useState } from "react";
import {
  AlertTriangle,
  ChevronDown,
  Clock,
  Cpu,
  HardDrive,
  Loader2,
  Plus,
  RotateCcw,
  UploadCloud,
  X,
  Zap,
} from "lucide-react";
import { useI18n } from "../../i18n/I18nContext";
import { AegisLogo } from "../AegisLogo";
import { agentBridge } from "../../services/agentBridge";
import type {
  ChatActionPlanCard,
  ChatAttachmentInput,
  ChatEventPayload,
  ChatMessage,
  ChatSession,
  ChatToolCallRecord,
  CloudQuotaInfo,
  HardwareProfile,
} from "../../types/agent";
import {
  estimateMediaBytes,
  MAX_ATTACHMENTS,
  MAX_TOTAL_MEDIA_BYTES,
  prepareChatAttachment,
  toAttachmentMeta,
} from "../../utils/chatAttachments";
import { ChatComposer } from "./ChatComposer";
import { ChatHistoryPopover } from "./ChatHistoryPopover";
import { ChatMessageBubble } from "./ChatMessageBubble";
import { InlineActionPlanCard } from "./InlineActionPlanCard";
import { InlineToolCallTrace } from "./InlineToolCallTrace";

interface AgentChatViewProps {
  isFleetServer: boolean;
  isSignedIn: boolean;
  guestQuota: CloudQuotaInfo | null;
  initialDraftPrompt?: string | null;
  onConsumeDraftPrompt?: () => void;
  onOpenAboutComputer: () => void;
  onOpenRollback: () => void;
  onOpenAccount: () => void;
  onQuotaRefresh: () => void;
}

export function AgentChatView({
  isFleetServer,
  isSignedIn,
  guestQuota,
  initialDraftPrompt,
  onConsumeDraftPrompt,
  onOpenAboutComputer,
  onOpenRollback,
  onOpenAccount,
  onQuotaRefresh,
}: AgentChatViewProps) {
  const { t } = useI18n();
  const [sessions, setSessions] = useState<ChatSession[]>([]);
  const [activeSessionId, setActiveSessionId] = useState<string | null>(null);
  const [messages, setMessages] = useState<ChatMessage[]>([]);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [draft, setDraft] = useState("");
  const [sending, setSending] = useState(false);
  const [busyPlanId, setBusyPlanId] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [hwProfile, setHwProfile] = useState<HardwareProfile | null>(null);
  const [aiModeLabel, setAiModeLabel] = useState<string>(t.chat.modeCloud);
  const [aiSource, setAiSource] = useState<string>("aegis_cloud");
  const [quotaHit, setQuotaHit] = useState<boolean>(false);

  const [pendingAttachments, setPendingAttachments] = useState<ChatAttachmentInput[]>([]);
  const [processingFiles, setProcessingFiles] = useState(false);
  const [dragActive, setDragActive] = useState(false);
  const dragDepthRef = useRef(0);

  const [attached, setAttached] = useState({
    telemetry: false,
    hardware: false,
    fleet: false,
  });

  // Live streaming indicators for the in-flight assistant turn
  const [thinkingDetail, setThinkingDetail] = useState<string | null>(null);
  const [liveToolName, setLiveToolName] = useState<string | null>(null);
  const [liveToolRecords, setLiveToolRecords] = useState<ChatToolCallRecord[]>([]);
  const [liveProposedPlan, setLiveProposedPlan] = useState<ChatActionPlanCard | null>(null);

  const historyRef = useRef<HTMLDivElement | null>(null);
  const scrollEndRef = useRef<HTMLDivElement | null>(null);
  const isSendingRef = useRef(false);
  const lastSendRef = useRef<{
    text: string;
    attachments: ChatAttachmentInput[];
    attachFlags?: string;
  } | null>(null);

  const loadSessions = useCallback(async () => {
    try {
      const list = await agentBridge.listChatSessions();
      setSessions(list);
      return list;
    } catch {
      return [];
    }
  }, []);

  const loadMessages = useCallback(async (sessionId: string) => {
    try {
      const msgs = await agentBridge.getChatMessages(sessionId);
      setMessages(msgs);
    } catch {
      setMessages([]);
    }
  }, []);

  useEffect(() => {
    void loadSessions().then((list) => {
      if (list.length > 0) {
        setActiveSessionId((prev) => prev ?? list[0].id);
      }
    });
    void agentBridge
      .getHardwareProfile()
      .then(setHwProfile)
      .catch(() => {});
    void agentBridge
      .getAiProviderConfig()
      .then((cfg) => {
        setAiSource(cfg.source);
        if (cfg.source === "user_config") {
          setAiModeLabel(`${t.chat.modeCustom} · ${cfg.model}`);
        } else if (cfg.source === "aegis_cloud") setAiModeLabel(t.chat.modeCloud);
        else if (cfg.source === "env_direct") setAiModeLabel(t.chat.modeEnv);
        else setAiModeLabel(t.chat.modeOffline);
      })
      .catch(() => {});
  }, [loadSessions, t.chat.modeCloud, t.chat.modeCustom, t.chat.modeEnv, t.chat.modeOffline]);

  useEffect(() => {
    if (activeSessionId) {
      void loadMessages(activeSessionId);
    } else {
      setMessages([]);
    }
  }, [activeSessionId, loadMessages]);

  useEffect(() => {
    if (initialDraftPrompt && initialDraftPrompt.trim()) {
      setDraft(initialDraftPrompt);
      onConsumeDraftPrompt?.();
    }
  }, [initialDraftPrompt, onConsumeDraftPrompt]);

  useEffect(() => {
    scrollEndRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [messages.length, sending, liveToolRecords.length, liveProposedPlan]);

  useEffect(() => {
    if (!historyOpen) return;
    const onOutside = (e: MouseEvent) => {
      if (historyRef.current && !historyRef.current.contains(e.target as Node)) {
        setHistoryOpen(false);
      }
    };
    window.addEventListener("mousedown", onOutside);
    return () => window.removeEventListener("mousedown", onOutside);
  }, [historyOpen]);

  // Listen for real-time Rust agentic chat events
  useEffect(() => {
    let unlisten: (() => void) | null = null;
    void agentBridge
      .listenChatEvent((ev: ChatEventPayload) => {
        if (activeSessionId && ev.sessionId !== activeSessionId) return;
        if (ev.kind === "thinking") {
          setThinkingDetail(ev.detail || t.chat.thinkingDefault);
        } else if (ev.kind === "tool_start") {
          setThinkingDetail(null);
          setLiveToolName(ev.toolName || null);
        } else if (ev.kind === "tool_done") {
          setLiveToolName(null);
          if (ev.toolName) {
            setLiveToolRecords((prev) => [
              ...prev,
              {
                id: `${Date.now()}-${prev.length}`,
                toolName: ev.toolName!,
                tier: ev.toolName === "propose_action_plan" ? "HITL_PLAN" : "TIER_1",
                argsJson: ev.argsJson || "{}",
                outputSummary: ev.outputSummary || "",
                durationMs: ev.durationMs || 0,
                success: ev.success ?? true,
              },
            ]);
          }
        } else if (ev.kind === "plan_proposed" && ev.plan) {
          setLiveProposedPlan(ev.plan);
        } else if (ev.kind === "error") {
          const detail = ev.detail || t.chat.aiError;
          setErrorMsg(
            detail.includes("{") && detail.includes("}")
              ? t.chat.errorUnreachable
              : detail,
          );
        }
      })
      .then((fn) => {
        if (fn) unlisten = fn;
      });
    return () => {
      if (unlisten) unlisten();
    };
  }, [activeSessionId, t.chat.thinkingDefault, t.chat.aiError]);

  const mapAttachmentError = (err: unknown): string => {
    const code = err instanceof Error ? err.message : String(err);
    if (code === "UNSUPPORTED_FILE") return t.chat.unsupportedFileError;
    if (code === "VIDEO_TOO_LARGE") return t.chat.videoTooLargeError;
    if (code === "VIDEO_CODEC_ERROR") return t.chat.videoCodecError;
    if (code === "DOC_TOO_LARGE") return t.chat.docTooLargeError;
    if (code === "IMAGE_TOO_LARGE") return t.chat.imageTooLargeError;
    return code;
  };

  const handleFilesSelected = async (incoming: FileList | File[]) => {
    const fileList = Array.from(incoming);
    if (fileList.length === 0) return;

    const remainingSlots = MAX_ATTACHMENTS - pendingAttachments.length;
    if (remainingSlots <= 0) {
      setErrorMsg(t.chat.maxFilesError);
      return;
    }

    const toProcess = fileList.slice(0, remainingSlots);
    if (fileList.length > remainingSlots) {
      setErrorMsg(t.chat.maxFilesError);
    } else {
      setErrorMsg(null);
    }

    setProcessingFiles(true);
    try {
      const nextItems: ChatAttachmentInput[] = [...pendingAttachments];
      for (const file of toProcess) {
        try {
          const prepared = await prepareChatAttachment(file);
          const candidate = [...nextItems, prepared];
          if (estimateMediaBytes(candidate) > MAX_TOTAL_MEDIA_BYTES) {
            setErrorMsg(t.chat.mediaLimitError);
            continue;
          }
          nextItems.push(prepared);
        } catch (err) {
          setErrorMsg(mapAttachmentError(err));
        }
      }
      setPendingAttachments(nextItems);
    } finally {
      setProcessingFiles(false);
    }
  };

  const handleRemoveAttachment = (id: string) => {
    setPendingAttachments((prev) => prev.filter((item) => item.id !== id));
  };

  const handleDragEnter = (e: React.DragEvent<HTMLDivElement>) => {
    if (!e.dataTransfer.types.includes("Files")) return;
    e.preventDefault();
    dragDepthRef.current += 1;
    setDragActive(true);
  };

  const handleDragOver = (e: React.DragEvent<HTMLDivElement>) => {
    if (!e.dataTransfer.types.includes("Files")) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "copy";
  };

  const handleDragLeave = (e: React.DragEvent<HTMLDivElement>) => {
    if (!e.dataTransfer.types.includes("Files")) return;
    e.preventDefault();
    dragDepthRef.current = Math.max(0, dragDepthRef.current - 1);
    if (dragDepthRef.current === 0) {
      setDragActive(false);
    }
  };

  const handleDrop = (e: React.DragEvent<HTMLDivElement>) => {
    if (!e.dataTransfer.files || e.dataTransfer.files.length === 0) return;
    e.preventDefault();
    dragDepthRef.current = 0;
    setDragActive(false);
    void handleFilesSelected(e.dataTransfer.files);
  };

  const handleNewChat = async () => {
    setErrorMsg(null);
    setLiveToolRecords([]);
    setLiveToolName(null);
    setLiveProposedPlan(null);
    setPendingAttachments([]);
    try {
      const created = await agentBridge.createChatSession(t.chat.newChat);
      setSessions((prev) => [created, ...prev]);
      setActiveSessionId(created.id);
      setMessages([]);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    }
  };

  const handleRenameSession = async (id: string, title: string) => {
    try {
      await agentBridge.renameChatSession(id, title);
      setSessions((prev) => prev.map((s) => (s.id === id ? { ...s, title } : s)));
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    }
  };

  const handleDeleteSession = async (id: string) => {
    try {
      await agentBridge.deleteChatSession(id);
      setSessions((prev) => {
        const next = prev.filter((s) => s.id !== id);
        if (activeSessionId === id) {
          setActiveSessionId(next.length > 0 ? next[0].id : null);
        }
        return next;
      });
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    }
  };

  const friendlyChatError = (raw: string): string => {
    if (raw.startsWith("GUEST_QUOTA_EXCEEDED:") || raw.startsWith("SESSION_EXPIRED:")) {
      return raw;
    }
    if (raw.includes("HTTP 409") || raw.includes("409 Conflict") || /"error"\s*:/.test(raw) && raw.includes("409")) {
      return t.chat.errorBusy;
    }
    if (raw.includes("HTTP 429") || raw.includes("429")) {
      return t.chat.errorRateLimited;
    }
    if (
      raw.includes("HTTP 502") ||
      raw.includes("HTTP 503") ||
      raw.includes("HTTP 504") ||
      raw.toLowerCase().includes("timed out") ||
      raw.toLowerCase().includes("network error")
    ) {
      return t.chat.errorUnreachable;
    }
    if (raw.includes("{") && raw.includes("}")) {
      return t.chat.errorUnreachable;
    }
    return raw;
  };

  const sendMessageText = async (
    rawText: string,
    attachmentsToSend: ChatAttachmentInput[] = pendingAttachments,
    retryLast = false,
  ) => {
    const trimmed = rawText.trim();
    if ((!trimmed && attachmentsToSend.length === 0) || processingFiles) return;
    if (isSendingRef.current || sending) return;
    isSendingRef.current = true;
    setErrorMsg(null);
    setSending(true);
    setThinkingDetail(t.chat.thinkingDefault);
    setLiveToolName(null);
    setLiveToolRecords([]);
    setLiveProposedPlan(null);

    let targetSessionId = activeSessionId;
    try {
      if (!targetSessionId) {
        const seedTitle = trimmed || attachmentsToSend[0]?.fileName || t.chat.newChat;
        const created = await agentBridge.createChatSession(seedTitle.slice(0, 48));
        targetSessionId = created.id;
        setSessions((prev) => [created, ...prev]);
        setActiveSessionId(created.id);
      }

      if (!retryLast) {
        const tempUserMsg: ChatMessage = {
          id: `temp-u-${Date.now()}`,
          sessionId: targetSessionId,
          role: "user",
          content: trimmed,
          toolCalls: [],
          attachments: attachmentsToSend.map(toAttachmentMeta),
          createdAt: new Date().toISOString(),
        };
        setMessages((prev) => [...prev, tempUserMsg]);
        setDraft("");
        setPendingAttachments([]);
      }

      const attachFlags = [
        attached.telemetry ? "telemetry" : "",
        attached.hardware ? "hardware" : "",
        attached.fleet ? "fleet" : "",
      ]
        .filter(Boolean)
        .join(",");

      lastSendRef.current = {
        text: trimmed,
        attachments: attachmentsToSend,
        attachFlags: attachFlags || undefined,
      };

      const assistantReply = await agentBridge.sendChatMessage(
        targetSessionId,
        trimmed,
        attachFlags || undefined,
        attachmentsToSend,
        retryLast,
      );
      setMessages((prev) => [...prev, assistantReply]);
      setQuotaHit(false);
      onQuotaRefresh();
      await loadSessions();
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      if (msg.startsWith("GUEST_QUOTA_EXCEEDED:")) {
        setQuotaHit(true);
        setErrorMsg(msg.replace("GUEST_QUOTA_EXCEEDED:", "").trim());
        onQuotaRefresh();
      } else {
        setErrorMsg(
          msg.startsWith("SESSION_EXPIRED:")
            ? msg.replace(/^SESSION_EXPIRED:\s*/, "")
            : friendlyChatError(msg),
        );
      }
    } finally {
      isSendingRef.current = false;
      setSending(false);
      setThinkingDetail(null);
      setLiveToolName(null);
      setLiveToolRecords([]);
      setLiveProposedPlan(null);
    }
  };

  const handleRetryLast = () => {
    const last = lastSendRef.current;
    if (!last) return;
    setErrorMsg(null);
    void sendMessageText(last.text, last.attachments, true);
  };

  const handleStop = () => {
    if (activeSessionId) {
      void agentBridge.cancelChatGeneration(activeSessionId);
    }
  };

  const handleApprovePlan = async (
    messageId: string,
    planId: string,
    selectedItemIds: string[],
  ) => {
    if (!activeSessionId) return;
    setBusyPlanId(planId);
    setErrorMsg(null);
    try {
      const updated = await agentBridge.approveChatActionPlan(
        activeSessionId,
        messageId,
        planId,
        selectedItemIds,
      );
      setMessages((prev) => prev.map((m) => (m.id === messageId ? updated : m)));
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setBusyPlanId(null);
    }
  };

  const handleRejectPlan = async (messageId: string, planId: string) => {
    if (!activeSessionId) return;
    setBusyPlanId(planId);
    try {
      const updated = await agentBridge.rejectChatActionPlan(
        activeSessionId,
        messageId,
        planId,
      );
      setMessages((prev) => prev.map((m) => (m.id === messageId ? updated : m)));
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : String(err));
    } finally {
      setBusyPlanId(null);
    }
  };

  const activeSession = sessions.find((s) => s.id === activeSessionId) ?? null;
  const specChip = hwProfile
    ? `${hwProfile.cpuModel.split(" ").slice(0, 3).join(" ")} • ${hwProfile.ramTotalGb.toFixed(0)} GB`
    : null;

  const starterPrompts = [
    { icon: Zap, text: t.chat.starterSlow },
    { icon: Cpu, text: t.chat.starterSpecs },
    { icon: AlertTriangle, text: t.chat.starterCrash },
    { icon: HardDrive, text: t.chat.starterClean },
  ];

  return (
    <div
      className="relative flex h-full min-h-0 flex-col pb-2"
      onDragEnter={handleDragEnter}
      onDragOver={handleDragOver}
      onDragLeave={handleDragLeave}
      onDrop={handleDrop}
    >
      {/* Drag & Drop Frosted Glass Overlay */}
      {dragActive && (
        <div className="pointer-events-none absolute inset-0 z-40 flex items-center justify-center rounded-2xl border-2 border-dashed border-white/40 bg-black/45 backdrop-blur-md">
          <div className="flex flex-col items-center gap-2 rounded-2xl border border-white/20 bg-zinc-950/75 px-7 py-5 text-center shadow-2xl">
            <UploadCloud className="h-8 w-8 text-white" />
            <p className="text-sm font-semibold text-white">{t.chat.dropOverlayTitle}</p>
            <p className="max-w-xs text-[11px] text-white/70">{t.chat.dropOverlaySub}</p>
          </div>
        </div>
      )}

      {/* Top Session Bar (1 clean compact row — zero double sidebar!) */}
      <header className="mx-auto flex w-full max-w-[780px] shrink-0 items-center justify-between gap-2 pb-3">
        <div ref={historyRef} className="relative min-w-0">
          <button
            type="button"
            onClick={() => setHistoryOpen((o) => !o)}
            className="aegis-subtle-surface aegis-text-primary inline-flex max-w-[300px] items-center gap-2 rounded-full px-3.5 py-1.5 text-xs font-semibold transition hover:opacity-85"
          >
            <Clock className="h-3.5 w-3.5 shrink-0 opacity-70" />
            <span className="truncate">{activeSession?.title || t.chat.newChat}</span>
            <ChevronDown className="h-3.5 w-3.5 shrink-0 opacity-60" />
          </button>

          <ChatHistoryPopover
            open={historyOpen}
            sessions={sessions}
            activeSessionId={activeSessionId}
            onClose={() => setHistoryOpen(false)}
            onSelectSession={(id) => setActiveSessionId(id)}
            onNewSession={() => void handleNewChat()}
            onRenameSession={(id, title) => void handleRenameSession(id, title)}
            onDeleteSession={(id) => void handleDeleteSession(id)}
          />
        </div>

        <div className="flex shrink-0 items-center gap-2">
          {specChip && (
            <button
              type="button"
              onClick={onOpenAboutComputer}
              title={t.chat.openAboutTooltip}
              className="aegis-subtle-surface aegis-text-secondary hidden items-center gap-1.5 rounded-full px-3 py-1.5 text-[11px] font-medium transition hover:opacity-85 sm:inline-flex"
            >
              <Cpu className="h-3 w-3" />
              <span className="max-w-[180px] truncate">{specChip}</span>
            </button>
          )}
          <button
            type="button"
            onClick={() => void handleNewChat()}
            className="inline-flex items-center gap-1.5 rounded-full bg-[#141416] px-3.5 py-1.5 text-xs font-semibold text-white transition hover:bg-zinc-800"
          >
            <Plus className="h-3.5 w-3.5" />
            {t.chat.newChat}
          </button>
        </div>
      </header>

      {/* Scrollable Message Stream */}
      <div className="aegis-scroll min-h-0 flex-1 overflow-y-auto px-1">
        <div className="mx-auto flex w-full max-w-[780px] flex-col gap-5 py-2">
          {messages.length === 0 && !sending ? (
            <div className="flex flex-col items-center justify-center py-10 text-center">
              <AegisLogo size={48} className="shadow-sm" />
              <h2 className="aegis-text-primary mt-4 text-xl font-bold tracking-tight">
                {t.chat.emptyGreeting}
              </h2>
              <p className="aegis-text-muted mt-1.5 max-w-md text-xs leading-relaxed">
                {t.chat.emptySubtitle}
              </p>

              {specChip && (
                <button
                  type="button"
                  onClick={onOpenAboutComputer}
                  className="aegis-subtle-surface aegis-text-secondary mt-3 inline-flex items-center gap-1.5 rounded-full px-3 py-1 text-[11px] font-medium hover:opacity-85"
                >
                  <Cpu className="h-3 w-3" />
                  <span>{hwProfile?.systemType || "PC"} • {specChip}</span>
                </button>
              )}

              <div className="mt-6 grid w-full max-w-[620px] grid-cols-1 gap-2.5 sm:grid-cols-2">
                {starterPrompts.map((item) => {
                  const Icon = item.icon;
                  return (
                    <button
                      key={item.text}
                      type="button"
                      onClick={() => void sendMessageText(item.text, [])}
                      className="aegis-card flex items-start gap-2.5 rounded-2xl p-3.5 text-left text-xs font-medium transition hover:opacity-90"
                    >
                      <Icon className="aegis-text-primary mt-0.5 h-4 w-4 shrink-0" />
                      <span className="aegis-text-primary leading-snug">{item.text}</span>
                    </button>
                  );
                })}
              </div>
            </div>
          ) : (
            messages.map((msg) => (
              <ChatMessageBubble
                key={msg.id}
                message={msg}
                busyPlanId={busyPlanId}
                onApprovePlan={(mid, pid, ids) => void handleApprovePlan(mid, pid, ids)}
                onRejectPlan={(mid, pid) => void handleRejectPlan(mid, pid)}
                onOpenRollback={onOpenRollback}
              />
            ))
          )}

          {/* Live In-Flight Assistant Status */}
          {sending && (
            <div className="flex items-start gap-3">
              <div className="mt-0.5 flex h-7 w-7 shrink-0 items-center justify-center rounded-xl bg-[#141416] text-white">
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              </div>
              <div className="min-w-0 flex-1">
                <InlineToolCallTrace calls={liveToolRecords} activeToolName={liveToolName} />
                {thinkingDetail && !liveToolName && (
                  <p className="aegis-text-muted text-xs">{thinkingDetail}</p>
                )}
                {liveProposedPlan && (
                  <InlineActionPlanCard
                    card={liveProposedPlan}
                    busy={false}
                    onApprove={() => {}}
                    onReject={() => {}}
                    onOpenRollback={onOpenRollback}
                  />
                )}
              </div>
            </div>
          )}

          {errorMsg && (
            <div className="flex items-start justify-between gap-3 rounded-2xl border border-rose-500/30 bg-rose-500/12 px-4 py-2.5 text-xs font-medium text-rose-500">
              <p className="min-w-0 flex-1 leading-relaxed">{errorMsg}</p>
              <div className="flex shrink-0 items-center gap-1.5">
                {!quotaHit && lastSendRef.current && (
                  <button
                    type="button"
                    onClick={handleRetryLast}
                    className="inline-flex items-center gap-1 rounded-full bg-rose-600 px-2.5 py-1 text-[10.5px] font-semibold text-white transition hover:bg-rose-500"
                  >
                    <RotateCcw className="h-3 w-3" />
                    {t.chat.retryBtn}
                  </button>
                )}
                <button
                  type="button"
                  onClick={() => setErrorMsg(null)}
                  title={t.chat.dismissError}
                  aria-label={t.chat.dismissError}
                  className="inline-flex h-6 w-6 items-center justify-center rounded-full text-rose-500 transition hover:bg-rose-500/15"
                >
                  <X className="h-3.5 w-3.5" />
                </button>
              </div>
            </div>
          )}

          <div ref={scrollEndRef} />
        </div>
      </div>

      {/* Guest Quota Upgrade CTA Bar (non-intrusive when <=2 left or exceeded) */}
      {!isSignedIn &&
        aiSource === "aegis_cloud" &&
        (quotaHit || (guestQuota && guestQuota.remainingToday <= 2)) && (
          <div className="mx-auto mb-1.5 flex w-full max-w-[780px] shrink-0 flex-wrap items-center justify-between gap-2 rounded-2xl border border-amber-500/30 bg-amber-500/12 px-3.5 py-2">
            <span className="aegis-text-primary text-[11px] font-medium">
              {t.account.guestLimitBarPrefix} ({guestQuota?.remainingToday ?? 0}/{guestQuota?.dailyLimit ?? 5}){" "}
              {t.account.guestLimitBarSuffix}
            </span>
            <button
              type="button"
              onClick={onOpenAccount}
              className="shrink-0 rounded-full bg-[#141416] px-3 py-1 text-[10.5px] font-semibold text-white transition hover:bg-zinc-800"
            >
              {t.account.signInVerifyBtn}
            </button>
          </div>
        )}

      {/* Floating Bottom Composer */}
      <ChatComposer
        value={draft}
        onChange={setDraft}
        sending={sending}
        aiModeLabel={aiModeLabel}
        isFleetServer={isFleetServer}
        attached={attached}
        onToggleAttach={(key) => setAttached((prev) => ({ ...prev, [key]: !prev[key] }))}
        attachments={pendingAttachments}
        processingFiles={processingFiles}
        onFilesSelected={(files) => void handleFilesSelected(files)}
        onRemoveAttachment={handleRemoveAttachment}
        onSend={() => void sendMessageText(draft, pendingAttachments)}
        onStop={handleStop}
      />
    </div>
  );
}
