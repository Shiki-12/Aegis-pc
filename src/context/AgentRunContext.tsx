import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { listen } from "@tauri-apps/api/event";
import { useI18n } from "../i18n/I18nContext";
import { agentBridge } from "../services/agentBridge";
import type { ChatAttachmentInput, ChatEventPayload, ChatMessage, ChatSession } from "../types/agent";
import { toAttachmentMeta } from "../utils/chatAttachments";
import {
  applyChatEvent,
  beginSessionRun,
  chatSidebarIndicator,
  emptySessionRun,
  finishSessionRun,
  hydrateSessionRun,
  pendingApprovalFromMessages,
  type ChatSidebarIndicator,
  type SessionRunState,
} from "./agentRunState";

interface LastSend {
  text: string;
  attachments: ChatAttachmentInput[];
  attachFlags?: string;
}

interface SendMessageInput {
  sessionId?: string | null;
  text: string;
  attachments?: ChatAttachmentInput[];
  attachFlags?: string;
  retryLast?: boolean;
  newChatTitle: string;
}

interface AgentRunContextValue {
  sessions: ChatSession[];
  activeSessionId: string | null;
  messagesBySession: Record<string, ChatMessage[]>;
  runsBySession: Record<string, SessionRunState>;
  busyPlanId: string | null;
  quotaHit: boolean;
  quotaRevision: number;
  sidebarIndicator: ChatSidebarIndicator;
  setActiveSessionId: (sessionId: string | null) => void;
  setChatTabActive: (active: boolean) => void;
  refreshSessions: () => Promise<ChatSession[]>;
  createSession: (title: string) => Promise<ChatSession>;
  renameSession: (sessionId: string, title: string) => Promise<void>;
  deleteSession: (sessionId: string) => Promise<void>;
  sendMessage: (input: SendMessageInput) => Promise<string | null>;
  retrySession: (sessionId: string) => Promise<void>;
  cancelSession: (sessionId: string) => Promise<void>;
  approvePlan: (sessionId: string, messageId: string, planId: string, selectedItemIds: string[]) => Promise<void>;
  rejectPlan: (sessionId: string, messageId: string, planId: string) => Promise<void>;
  clearSessionError: (sessionId: string) => void;
  markSessionSeen: (sessionId: string) => void;
}

const AgentRunContext = createContext<AgentRunContextValue | null>(null);

export function AgentRunProvider({ children }: { children: ReactNode }) {
  const { t } = useI18n();
  const [sessions, setSessions] = useState<ChatSession[]>([]);
  const [activeSessionId, setActiveSessionIdState] = useState<string | null>(null);
  const [messagesBySession, setMessagesBySession] = useState<Record<string, ChatMessage[]>>({});
  const [runsBySession, setRunsBySession] = useState<Record<string, SessionRunState>>({});
  const [busyPlanId, setBusyPlanId] = useState<string | null>(null);
  const [quotaHit, setQuotaHit] = useState(false);
  const [quotaRevision, setQuotaRevision] = useState(0);
  const [chatTabActive, setChatTabActiveState] = useState(false);

  const runsRef = useRef(runsBySession);
  const activeSessionRef = useRef(activeSessionId);
  const chatTabRef = useRef(chatTabActive);
  const lastSendRef = useRef<Record<string, LastSend>>({});
  const inFlightRef = useRef<Set<string>>(new Set());
  const thinkingFallbackRef = useRef(t.chat.thinkingDefault);
  const tRef = useRef(t);

  runsRef.current = runsBySession;
  activeSessionRef.current = activeSessionId;
  chatTabRef.current = chatTabActive;
  thinkingFallbackRef.current = t.chat.thinkingDefault;
  tRef.current = t;

  const patchRun = useCallback((sessionId: string, update: (current: SessionRunState) => SessionRunState) => {
    setRunsBySession((prev) => {
      const current = prev[sessionId] ?? emptySessionRun(sessionId);
      return { ...prev, [sessionId]: update(current) };
    });
  }, []);

  const reloadSessionMessages = useCallback(async (sessionId: string) => {
    try {
      const msgs = await agentBridge.getChatMessages(sessionId);
      setMessagesBySession((prev) => ({ ...prev, [sessionId]: msgs }));
      const pending = pendingApprovalFromMessages(msgs);
      if (pending) {
        patchRun(sessionId, (current) => ({
          ...current,
          pendingApproval: pending,
          phase: current.isRunning ? current.phase : "awaiting_approval",
        }));
      }
      return msgs;
    } catch {
      return [];
    }
  }, [patchRun]);

  const refreshSessions = useCallback(async () => {
    try {
      const list = await agentBridge.listChatSessions();
      setSessions(list);
      setActiveSessionIdState((prev) => prev ?? list[0]?.id ?? null);
      return list;
    } catch {
      return [];
    }
  }, []);

  const friendlyChatError = useCallback((raw: string): string => {
    const copy = tRef.current.chat;
    if (raw.startsWith("GUEST_QUOTA_EXCEEDED:") || raw.startsWith("SESSION_EXPIRED:")) {
      return raw;
    }
    if (raw.includes("HTTP 409") || raw.includes("409 Conflict") || (/"error"\s*:/.test(raw) && raw.includes("409"))) {
      return copy.errorBusy;
    }
    if (raw.includes("HTTP 429") || raw.includes("429")) {
      return copy.errorRateLimited;
    }
    if (
      raw.includes("HTTP 502") ||
      raw.includes("HTTP 503") ||
      raw.includes("HTTP 504") ||
      raw.toLowerCase().includes("timed out") ||
      raw.toLowerCase().includes("network error")
    ) {
      return copy.errorUnreachable;
    }
    if (raw.includes("{") && raw.includes("}")) {
      return copy.errorUnreachable;
    }
    return raw;
  }, []);

  const settleRun = useCallback(
    async (sessionId: string, error?: string | null) => {
      const msgs = await reloadSessionMessages(sessionId);
      const pending = pendingApprovalFromMessages(msgs);
      const viewing = chatTabRef.current && activeSessionRef.current === sessionId;
      patchRun(sessionId, (current) =>
        finishSessionRun(current, {
          error: error ?? null,
          pendingApproval: pending,
          unread: !viewing,
        }),
      );
      await refreshSessions();
      setQuotaRevision((n) => n + 1);
    },
    [patchRun, refreshSessions, reloadSessionMessages],
  );

  useEffect(() => {
    let unlisten: (() => void) | null = null;
    let cancelled = false;
    void agentBridge
      .listenChatEvent((ev: ChatEventPayload) => {
        patchRun(ev.sessionId, (current) => applyChatEvent(current, ev, thinkingFallbackRef.current));
        if (ev.kind === "assistant_message" || ev.kind === "error" || ev.kind === "plan_proposed") {
          void reloadSessionMessages(ev.sessionId);
        }
        if (ev.kind === "assistant_message" || ev.kind === "error" || ev.kind === "plan_proposed") {
          const viewing = chatTabRef.current && activeSessionRef.current === ev.sessionId;
          if (!viewing) {
            patchRun(ev.sessionId, (current) => ({ ...current, hasUnreadUpdate: true }));
          }
        }
      })
      .then((fn) => {
        if (cancelled) {
          fn?.();
          return;
        }
        if (fn) unlisten = fn;
      });
    return () => {
      cancelled = true;
      if (unlisten) unlisten();
    };
  }, [patchRun, reloadSessionMessages]);

  useEffect(() => {
    let unlisten: (() => void) | null = null;
    let cancelled = false;
    if (agentBridge.isDesktop()) {
      void listen("aegis://cloud-chat-updated", () => {
        void refreshSessions();
        const sessionId = activeSessionRef.current;
        if (sessionId) void reloadSessionMessages(sessionId);
      }).then((fn) => {
        if (cancelled) {
          fn();
          return;
        }
        unlisten = fn;
      });
    }
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [refreshSessions, reloadSessionMessages]);

  useEffect(() => {
    void refreshSessions();
    void agentBridge
      .getActiveAgentRuns()
      .then(async (runs) => {
        for (const status of runs) {
          patchRun(status.sessionId, (current) => hydrateSessionRun(current, status));
          await reloadSessionMessages(status.sessionId);
        }
      })
      .catch(() => {});
  }, [patchRun, refreshSessions, reloadSessionMessages]);

  useEffect(() => {
    if (!activeSessionId) return;
    if (messagesBySession[activeSessionId]) return;
    void reloadSessionMessages(activeSessionId);
  }, [activeSessionId, messagesBySession, reloadSessionMessages]);

  const setActiveSessionId = useCallback((sessionId: string | null) => {
    setActiveSessionIdState(sessionId);
    if (sessionId && chatTabRef.current) {
      patchRun(sessionId, (current) => ({ ...current, hasUnreadUpdate: false }));
    }
  }, [patchRun]);

  useEffect(() => {
    setMessagesBySession((prev) => {
      const keep = new Set<string>();
      if (activeSessionId) keep.add(activeSessionId);
      for (const [sessionId, run] of Object.entries(runsBySession)) {
        if (run.isRunning) keep.add(sessionId);
      }
      let changed = false;
      const next: Record<string, ChatMessage[]> = {};
      for (const [sessionId, msgs] of Object.entries(prev)) {
        if (keep.has(sessionId)) {
          next[sessionId] = msgs;
        } else {
          changed = true;
          for (const msg of msgs) {
            for (const att of msg.attachments ?? []) {
              if (att.previewDataUrl?.startsWith("blob:")) {
                URL.revokeObjectURL(att.previewDataUrl);
              }
            }
          }
        }
      }
      return changed ? next : prev;
    });
  }, [activeSessionId, runsBySession]);

  const setChatTabActive = useCallback((active: boolean) => {
    setChatTabActiveState(active);
    chatTabRef.current = active;
    const sessionId = activeSessionRef.current;
    if (active && sessionId) {
      patchRun(sessionId, (current) => ({ ...current, hasUnreadUpdate: false }));
    }
  }, [patchRun]);

  const createSession = useCallback(async (title: string) => {
    const created = await agentBridge.createChatSession(title);
    setSessions((prev) => [created, ...prev]);
    setActiveSessionIdState(created.id);
    setMessagesBySession((prev) => ({ ...prev, [created.id]: [] }));
    return created;
  }, []);

  const renameSession = useCallback(async (sessionId: string, title: string) => {
    await agentBridge.renameChatSession(sessionId, title);
    setSessions((prev) => prev.map((session) => (session.id === sessionId ? { ...session, title } : session)));
  }, []);

  const deleteSession = useCallback(async (sessionId: string) => {
    await agentBridge.deleteChatSession(sessionId);
    setSessions((prev) => {
      const next = prev.filter((session) => session.id !== sessionId);
      setActiveSessionIdState((current) => (current === sessionId ? next[0]?.id ?? null : current));
      return next;
    });
    setMessagesBySession((prev) => {
      const next = { ...prev };
      delete next[sessionId];
      return next;
    });
    setRunsBySession((prev) => {
      const next = { ...prev };
      delete next[sessionId];
      return next;
    });
  }, []);

  const sendMessage = useCallback(
    async (input: SendMessageInput): Promise<string | null> => {
      const trimmed = input.text.trim();
      const attachments = input.attachments ?? [];
      if (!trimmed && attachments.length === 0) return input.sessionId ?? null;

      let sessionId = input.sessionId ?? null;
      if (!sessionId) {
        const created = await createSession((trimmed || attachments[0]?.fileName || input.newChatTitle).slice(0, 48));
        sessionId = created.id;
      }
      if (inFlightRef.current.has(sessionId) || runsRef.current[sessionId]?.isRunning) return sessionId;
      inFlightRef.current.add(sessionId);

      const retryLast = Boolean(input.retryLast);
      lastSendRef.current[sessionId] = {
        text: trimmed,
        attachments,
        attachFlags: input.attachFlags,
      };
      setQuotaHit(false);
      patchRun(sessionId, () => beginSessionRun(sessionId!, thinkingFallbackRef.current));

      if (!retryLast) {
        const tempUserMsg: ChatMessage = {
          id: `temp-u-${Date.now()}`,
          sessionId,
          role: "user",
          content: trimmed,
          toolCalls: [],
          attachments: attachments.map(toAttachmentMeta),
          createdAt: new Date().toISOString(),
        };
        setMessagesBySession((prev) => ({
          ...prev,
          [sessionId!]: [...(prev[sessionId!] ?? []), tempUserMsg],
        }));
      }

      try {
        await agentBridge.sendChatMessage(
          sessionId,
          trimmed,
          input.attachFlags,
          attachments,
          retryLast,
        );
        await settleRun(sessionId);
        const last = lastSendRef.current[sessionId];
        if (last) {
          lastSendRef.current[sessionId] = { ...last, attachments: [] };
        }
      } catch (err) {
        const raw = err instanceof Error ? err.message : String(err);
        let message = raw;
        if (raw.startsWith("GUEST_QUOTA_EXCEEDED:")) {
          setQuotaHit(true);
          message = raw.replace("GUEST_QUOTA_EXCEEDED:", "").trim();
        } else if (raw.startsWith("SESSION_EXPIRED:")) {
          message = raw.replace(/^SESSION_EXPIRED:\s*/, "");
        } else {
          message = friendlyChatError(raw);
        }
        await settleRun(sessionId, message);
      } finally {
        inFlightRef.current.delete(sessionId);
      }
      return sessionId;
    },
    [createSession, friendlyChatError, patchRun, settleRun],
  );

  const retrySession = useCallback(
    async (sessionId: string) => {
      const last = lastSendRef.current[sessionId];
      if (!last) return;
      patchRun(sessionId, (current) => ({ ...current, lastError: null }));
      await sendMessage({
        sessionId,
        text: last.text,
        attachments: last.attachments,
        attachFlags: last.attachFlags,
        retryLast: true,
        newChatTitle: tRef.current.chat.newChat,
      });
    },
    [patchRun, sendMessage],
  );

  const cancelSession = useCallback(async (sessionId: string) => {
    await agentBridge.cancelChatGeneration(sessionId);
  }, []);

  const approvePlan = useCallback(
    async (sessionId: string, messageId: string, planId: string, selectedItemIds: string[]) => {
      setBusyPlanId(planId);
      patchRun(sessionId, (current) => ({
        ...current,
        isRunning: true,
        phase: "executing_tool",
        lastError: null,
      }));
      try {
        await agentBridge.approveChatActionPlan(sessionId, messageId, planId, selectedItemIds);
        await settleRun(sessionId);
      } catch (err) {
        const raw = err instanceof Error ? err.message : String(err);
        await settleRun(sessionId, friendlyChatError(raw));
      } finally {
        setBusyPlanId(null);
      }
    },
    [friendlyChatError, patchRun, settleRun],
  );

  const rejectPlan = useCallback(
    async (sessionId: string, messageId: string, planId: string) => {
      setBusyPlanId(planId);
      try {
        await agentBridge.rejectChatActionPlan(sessionId, messageId, planId);
        await settleRun(sessionId);
      } catch (err) {
        const raw = err instanceof Error ? err.message : String(err);
        await settleRun(sessionId, friendlyChatError(raw));
      } finally {
        setBusyPlanId(null);
      }
    },
    [friendlyChatError, settleRun],
  );

  const clearSessionError = useCallback((sessionId: string) => {
    patchRun(sessionId, (current) => ({ ...current, lastError: null, phase: current.isRunning ? current.phase : "idle" }));
  }, [patchRun]);

  const markSessionSeen = useCallback((sessionId: string) => {
    patchRun(sessionId, (current) => ({ ...current, hasUnreadUpdate: false }));
  }, [patchRun]);

  const sidebarIndicator = useMemo(
    () => chatSidebarIndicator(runsBySession, chatTabActive),
    [runsBySession, chatTabActive],
  );

  const value = useMemo<AgentRunContextValue>(
    () => ({
      sessions,
      activeSessionId,
      messagesBySession,
      runsBySession,
      busyPlanId,
      quotaHit,
      quotaRevision,
      sidebarIndicator,
      setActiveSessionId,
      setChatTabActive,
      refreshSessions,
      createSession,
      renameSession,
      deleteSession,
      sendMessage,
      retrySession,
      cancelSession,
      approvePlan,
      rejectPlan,
      clearSessionError,
      markSessionSeen,
    }),
    [
      sessions,
      activeSessionId,
      messagesBySession,
      runsBySession,
      busyPlanId,
      quotaHit,
      quotaRevision,
      sidebarIndicator,
      setActiveSessionId,
      setChatTabActive,
      refreshSessions,
      createSession,
      renameSession,
      deleteSession,
      sendMessage,
      retrySession,
      cancelSession,
      approvePlan,
      rejectPlan,
      clearSessionError,
      markSessionSeen,
    ],
  );

  return <AgentRunContext.Provider value={value}>{children}</AgentRunContext.Provider>;
}

export function useAgentRun(): AgentRunContextValue {
  const ctx = useContext(AgentRunContext);
  if (!ctx) {
    throw new Error("useAgentRun must be used within AgentRunProvider");
  }
  return ctx;
}
