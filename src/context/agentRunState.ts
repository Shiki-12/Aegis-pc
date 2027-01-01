import type { ChatActionPlanCard, ChatEventPayload, ChatMessage, ChatToolCallRecord } from "../types/agent";

export type AgentRunPhase = "idle" | "thinking" | "executing_tool" | "awaiting_approval" | "error";

export interface SessionRunState {
  sessionId: string;
  isRunning: boolean;
  phase: AgentRunPhase;
  statusText: string | null;
  liveToolName: string | null;
  liveTraceSteps: ChatToolCallRecord[];
  pendingApproval: ChatActionPlanCard | null;
  lastError: string | null;
  hasUnreadUpdate: boolean;
  canRetry: boolean;
}

export interface BackendSessionRunStatus {
  sessionId: string;
  isRunning: boolean;
  phase: string;
  statusText?: string | null;
  activeToolName?: string | null;
  liveTraceSteps: ChatToolCallRecord[];
  pendingApproval?: ChatActionPlanCard | null;
  pendingApprovalPlanId?: string | null;
  lastError?: string | null;
}

export function emptySessionRun(sessionId: string): SessionRunState {
  return {
    sessionId,
    isRunning: false,
    phase: "idle",
    statusText: null,
    liveToolName: null,
    liveTraceSteps: [],
    pendingApproval: null,
    lastError: null,
    hasUnreadUpdate: false,
    canRetry: false,
  };
}

export function beginSessionRun(sessionId: string, statusText: string): SessionRunState {
  return {
    ...emptySessionRun(sessionId),
    isRunning: true,
    phase: "thinking",
    statusText,
    canRetry: true,
  };
}

export function applyChatEvent(
  current: SessionRunState | undefined,
  event: ChatEventPayload,
  thinkingFallback: string,
): SessionRunState {
  const base = current ?? emptySessionRun(event.sessionId);
  if (event.kind === "thinking") {
    return {
      ...base,
      isRunning: true,
      phase: "thinking",
      statusText: event.detail || thinkingFallback,
      liveToolName: null,
      lastError: null,
    };
  }
  if (event.kind === "tool_start") {
    return {
      ...base,
      isRunning: true,
      phase: "executing_tool",
      statusText: null,
      liveToolName: event.toolName || null,
    };
  }
  if (event.kind === "tool_done") {
    const step: ChatToolCallRecord | null = event.toolName
      ? {
          id: `${event.toolName}-${base.liveTraceSteps.length}`,
          toolName: event.toolName,
          tier: event.toolName === "propose_action_plan" ? "HITL_PLAN" : "TIER_1",
          argsJson: event.argsJson || "{}",
          outputSummary: event.outputSummary || "",
          durationMs: event.durationMs || 0,
          success: event.success ?? true,
        }
      : null;
    return {
      ...base,
      isRunning: true,
      phase: "thinking",
      liveToolName: null,
      liveTraceSteps: step ? [...base.liveTraceSteps, step] : base.liveTraceSteps,
    };
  }
  if (event.kind === "plan_proposed" && event.plan) {
    return {
      ...base,
      phase: "awaiting_approval",
      pendingApproval: event.plan,
      statusText: event.plan.status,
    };
  }
  if (event.kind === "error") {
    return {
      ...base,
      isRunning: false,
      phase: "error",
      liveToolName: null,
      lastError: event.detail || base.lastError,
      statusText: event.detail || base.statusText,
    };
  }
  if (event.kind === "assistant_message") {
    const plan = event.plan ?? event.message?.actionPlan ?? base.pendingApproval;
    const awaiting = plan?.status === "AWAITING_HUMAN_APPROVAL";
    return {
      ...base,
      isRunning: false,
      phase: awaiting ? "awaiting_approval" : "idle",
      liveToolName: null,
      statusText: null,
      pendingApproval: awaiting ? plan : null,
      lastError: null,
    };
  }
  return base;
}

export function hydrateSessionRun(
  current: SessionRunState | undefined,
  status: BackendSessionRunStatus,
): SessionRunState {
  const base = current ?? emptySessionRun(status.sessionId);
  const phase = normalizePhase(status.phase, status.isRunning, Boolean(status.pendingApproval));
  return {
    ...base,
    sessionId: status.sessionId,
    isRunning: status.isRunning,
    phase,
    statusText: status.statusText ?? base.statusText,
    liveToolName: status.activeToolName ?? null,
    liveTraceSteps: status.liveTraceSteps.length > 0 ? status.liveTraceSteps : base.liveTraceSteps,
    pendingApproval: status.pendingApproval ?? base.pendingApproval,
    lastError: status.lastError ?? base.lastError,
  };
}

export function finishSessionRun(
  current: SessionRunState,
  outcome: { error?: string | null; pendingApproval?: ChatActionPlanCard | null; unread: boolean },
): SessionRunState {
  const pending = outcome.pendingApproval ?? current.pendingApproval;
  const awaiting = pending?.status === "AWAITING_HUMAN_APPROVAL";
  if (outcome.error) {
    return {
      ...current,
      isRunning: false,
      phase: "error",
      liveToolName: null,
      lastError: outcome.error,
      hasUnreadUpdate: outcome.unread || current.hasUnreadUpdate,
    };
  }
  return {
    ...current,
    isRunning: false,
    phase: awaiting ? "awaiting_approval" : "idle",
    liveToolName: null,
    statusText: null,
    pendingApproval: awaiting ? pending : null,
    lastError: null,
    hasUnreadUpdate: outcome.unread || current.hasUnreadUpdate,
  };
}

export function pendingApprovalFromMessages(messages: ChatMessage[]): ChatActionPlanCard | null {
  for (let i = messages.length - 1; i >= 0; i -= 1) {
    const plan = messages[i]?.actionPlan;
    if (plan?.status === "AWAITING_HUMAN_APPROVAL") return plan;
  }
  return null;
}

export type ChatSidebarIndicator = "running" | "unread" | "approval" | null;

export function chatSidebarIndicator(
  runs: Record<string, SessionRunState>,
  chatTabActive: boolean,
): ChatSidebarIndicator {
  if (chatTabActive) return null;
  const list = Object.values(runs);
  if (list.some((run) => run.hasUnreadUpdate && run.pendingApproval?.status === "AWAITING_HUMAN_APPROVAL")) {
    return "approval";
  }
  if (list.some((run) => run.hasUnreadUpdate)) return "unread";
  if (list.some((run) => run.isRunning)) return "running";
  return null;
}

function normalizePhase(phase: string, isRunning: boolean, awaiting: boolean): AgentRunPhase {
  if (phase === "thinking" || phase === "executing_tool" || phase === "awaiting_approval" || phase === "error") {
    return phase;
  }
  if (awaiting) return "awaiting_approval";
  if (isRunning) return "thinking";
  return "idle";
}
