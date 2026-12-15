/**
 * Placeholder types for AegisPC Agent State Machine & Tauri IPC Tool Calling.
 * Business logic will be implemented in subsequent milestones.
 */

export type AgentState =
  | "IDLE"
  | "DIAGNOSING"
  | "PLANNING"
  | "AWAITING_APPROVAL"
  | "EXECUTING"
  | "VERIFYING"
  | "ROLLED_BACK"
  | "ERROR";

export type ToolTier = "TIER1_READONLY" | "TIER2_MUTATING";

export interface TelemetrySnapshot {
  timestamp: string;
  cpuUsagePercent: number;
  memoryUsedMb: number;
  memoryTotalMb: number;
  simulationMode: boolean;
}

export interface ToolCallTrace {
  id: string;
  toolName: string;
  tier: ToolTier;
  status: "PENDING" | "APPROVED" | "EXECUTED" | "REJECTED" | "ROLLED_BACK";
  timestamp: string;
  summary: string;
}

export interface ActionPlanProposal {
  planId: string;
  state: AgentState;
  diagnosisSummary: string;
  approvalRequired: boolean;
  approvalToken?: string;
}

export interface RollbackRecord {
  snapshotId: string;
  planId: string;
  createdAt: string;
  targetDescription: string;
  restored: boolean;
}
