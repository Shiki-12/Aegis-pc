export type AgentState =
  | "MONITORING"
  | "TRIGGERED"
  | "DIAGNOSING"
  | "PLANNING"
  | "AWAITING_HUMAN_APPROVAL"
  | "SNAPSHOTTING"
  | "EXECUTING"
  | "VERIFYING"
  | "COMPLETED"
  | "ROLLED_BACK";

export type WindowMaterial = "acrylic" | "mica" | "solid";

export type SurfaceContrast = "soft" | "balanced" | "high";

export type GlassTheme = "light" | "dark";

export type ActiveView = "health" | "plan" | "trace" | "rollback" | "settings";

export type DaemonStatusMode = "ACTIVE" | "IDLE" | "OFFLINE_DEGRADED";

export type RiskLevel = "LOW" | "MEDIUM" | "HIGH";

export type SimulationScenarioId =
  | "app_crash_0xc0000005"
  | "ram_bottleneck_bloat"
  | "outdated_driver_winget";

export interface AppearanceSettings {
  material: WindowMaterial;
  opacity: number;
  contrast: SurfaceContrast;
  glassTheme: GlassTheme;
  reduceMotion: boolean;
  supportsNativeMica: boolean;
}

export interface DaemonSettings {
  ramThresholdPercent: number;
  diskThresholdGb: number;
  pollIntervalSecs: 2 | 5;
}

export interface PrivilegeStatus {
  isAdmin: boolean;
  osVersion: string;
  computerNameMasked: string;
  supportsNativeMica: boolean;
}

export interface ProcessEntry {
  pid: number;
  name: string;
  memoryMb: number;
  cpuPercent: number;
  isProtected: boolean;
}

export interface TelemetryPoint {
  label: string;
  cpuPercent: number;
  ramPercent: number;
}

export interface SystemTelemetry {
  cpuPercent: number;
  ramUsedGb: number;
  ramTotalGb: number;
  ramPercent: number;
  diskFreeGb: number;
  diskTotalGb: number;
  diskFreePercent: number;
  healthScore: number;
  uptimeSeconds: number;
  daemonStatus: DaemonStatusMode;
  history: TelemetryPoint[];
  isRealTelemetry: boolean;
}

export interface HygieneBreakdown {
  startupScore: number;
  startupItemsCount: number;
  cacheScore: number;
  reclaimableGb: number;
  healthScore: number;
  lastScannedAt: string;
}

export interface PlanItem {
  id: string;
  title: string;
  whyRecommended: string;
  riskLevel: RiskLevel;
  estimatedImpact: string;
  reversible: boolean;
  reversibilityLabel: string;
  toolName: string;
  toolArgs: Record<string, unknown>;
  selected: boolean;
  status: "PENDING" | "SKIPPED" | "EXECUTING" | "DONE" | "FAILED" | "ROLLED_BACK";
}

export interface BeforeAfterComparison {
  ramBeforePercent: number;
  ramAfterPercent: number;
  ramSavedGb: number;
  diskBeforeFreeGb: number;
  diskAfterFreeGb: number;
  diskSavedGb: number;
  healthBefore: number;
  healthAfter: number;
  verificationNote: string;
}

export interface ActionPlan {
  id: string;
  scenarioId?: SimulationScenarioId;
  createdAt: string;
  triggerTitle: string;
  plainSummary: string;
  rootCause: string;
  totalEstimatedSavings: string;
  autoSnapshotReady: boolean;
  approvalToken?: string;
  items: PlanItem[];
  beforeAfter?: BeforeAfterComparison;
}

export interface TraceEvent {
  id: string;
  timestamp: string;
  phase: string;
  state: AgentState;
  thought: string;
  toolName?: string;
  toolTier?: "TIER_1" | "TIER_2";
  toolArgsSummary?: string;
  toolOutputSummary?: string;
  durationMs?: number;
  status: "INFO" | "RUNNING" | "SUCCESS" | "GATE" | "WARNING" | "ROLLED_BACK";
}

export interface RollbackSession {
  id: string;
  executedAt: string;
  triggerTitle: string;
  summaryBeforeAfter: string;
  savedRamGb: number;
  savedDiskGb: number;
  actionsCount: number;
  canRollback: boolean;
  rolledBack: boolean;
  snapshotId: string;
}

export interface AegisStoreSnapshot {
  isTauriRuntime: boolean;
  appearance: AppearanceSettings;
  daemonSettings: DaemonSettings;
  privilege: PrivilegeStatus;
  topProcesses: ProcessEntry[];
  simulationMode: boolean;
  offlineMode: boolean;
  agentState: AgentState;
  telemetry: SystemTelemetry;
  hygiene: HygieneBreakdown;
  activePlan: ActionPlan | null;
  traceEvents: TraceEvent[];
  rollbackHistory: RollbackSession[];
  activeScenarioLabel: string | null;
  statusBanner: string | null;
}
