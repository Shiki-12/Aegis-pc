/**
 * Guards the chat-run state machine that must survive tab switches.
 * Mirrors src/context/agentRunState.ts for the cases the Chat view depends on.
 */

function emptySessionRun(sessionId) {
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

function applyChatEvent(current, event, thinkingFallback) {
  const base = current ?? emptySessionRun(event.sessionId);
  if (event.kind === "thinking") {
    return { ...base, isRunning: true, phase: "thinking", statusText: event.detail || thinkingFallback, liveToolName: null, lastError: null };
  }
  if (event.kind === "tool_start") {
    return { ...base, isRunning: true, phase: "executing_tool", statusText: event.toolName || base.statusText, liveToolName: event.toolName || null };
  }
  if (event.kind === "tool_done") {
    const step = event.toolName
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
    return { ...base, phase: "awaiting_approval", pendingApproval: event.plan, statusText: event.plan.status };
  }
  if (event.kind === "error") {
    return { ...base, isRunning: false, phase: "error", liveToolName: null, lastError: event.detail || base.lastError };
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

function chatSidebarIndicator(runs, chatTabActive) {
  if (chatTabActive) return null;
  const list = Object.values(runs);
  if (list.some((run) => run.hasUnreadUpdate && run.pendingApproval?.status === "AWAITING_HUMAN_APPROVAL")) return "approval";
  if (list.some((run) => run.hasUnreadUpdate)) return "unread";
  if (list.some((run) => run.isRunning)) return "running";
  return null;
}

function assert(condition, message) {
  if (!condition) {
    console.error(`FAIL: ${message}`);
    process.exit(1);
  }
}

let run = applyChatEvent(undefined, { sessionId: "s1", kind: "thinking", detail: "Checking disk" }, "Thinking...");
assert(run.isRunning && run.phase === "thinking" && run.statusText === "Checking disk", "thinking event keeps the run alive");

run = applyChatEvent(run, { sessionId: "s1", kind: "tool_start", toolName: "get_disk_health" }, "Thinking...");
assert(run.phase === "executing_tool" && run.liveToolName === "get_disk_health", "tool start stays visible");

run = applyChatEvent(run, {
  sessionId: "s1",
  kind: "tool_done",
  toolName: "get_disk_health",
  outputSummary: "Healthy",
  durationMs: 12,
  success: true,
}, "Thinking...");
assert(run.liveTraceSteps.length === 1 && run.liveTraceSteps[0].toolName === "get_disk_health", "tool trace is retained");

run = applyChatEvent(run, { sessionId: "s1", kind: "assistant_message" }, "Thinking...");
assert(!run.isRunning && run.phase === "idle", "completion clears the in-flight run");

const plan = { status: "AWAITING_HUMAN_APPROVAL", plan: { id: "plan-1" } };
run = applyChatEvent(run, { sessionId: "s1", kind: "plan_proposed", plan }, "Thinking...");
assert(run.pendingApproval?.plan.id === "plan-1" && run.phase === "awaiting_approval", "approval request is retained");

assert(chatSidebarIndicator({ s1: { ...run, isRunning: true, hasUnreadUpdate: false } }, false) === "running", "background run shows a dot");
assert(chatSidebarIndicator({ s1: { ...run, isRunning: false, hasUnreadUpdate: true } }, false) === "approval", "unseen approval shows a badge");
assert(chatSidebarIndicator({ s1: { ...emptySessionRun("s1"), hasUnreadUpdate: true } }, false) === "unread", "unseen reply shows a badge");
assert(chatSidebarIndicator({ s1: { ...run, isRunning: true } }, true) === null, "chat tab hides the sidebar indicator");

console.log("agent run state: PASS");
