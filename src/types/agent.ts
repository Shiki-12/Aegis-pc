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

export type ActiveView =
  | "health"
  | "details"
  | "maintenance"
  | "fleet"
  | "chat"
  | "plan"
  | "trace"
  | "rollback"
  | "remote"
  | "account"
  | "settings";

export type MaintenanceSubTab = "cleaner" | "crashes" | "drivers" | "updates";

export type DetailsSubTab =
  | "performance"
  | "processes"
  | "network"
  | "startup"
  | "thermal"
  | "about";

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
  isWindows11?: boolean;
}

export interface DaemonSettings {
  ramThresholdPercent: number;
  diskThresholdGb: number;
  pollIntervalSecs: 2 | 5;
}

export interface PlatformCapabilities {
  nativeMica: boolean;
  systemServices: boolean;
  winget: boolean;
  windowsRestorePoints: boolean;
  powershellDiagnostics: boolean;
  ramTrim: boolean;
  xdgAutostart: boolean;
  taskManagerStartup: boolean;
  credentialStorage: boolean;
  globalHotkeys: boolean;
  notifications: boolean;
  tray: boolean;
  crashDiagnostics: boolean;
  hardwareDiagnostics: boolean;
  packageManager: boolean;
  powerProfiles: boolean;
  packageMutations: boolean;
  powerProfileMutations: boolean;
  hardwareMutations: boolean;
  cacheCleanup: boolean;
  credentialStorageMessage: string;
}

export interface PlatformInfo {
  platform: string;
  osVersion: string;
  kernelVersion: string;
  distro: string;
  sessionType: string;
  desktopEnvironment: string;
  elevationMethod: string;
  capabilities: PlatformCapabilities;
}

export interface PrivilegeStatus {
  isAdmin: boolean;
  osVersion: string;
  computerNameMasked: string;
  supportsNativeMica: boolean;
  isWindows11?: boolean;
  platform?: string;
  distro?: string;
  sessionType?: string;
  elevationMethod?: string;
  capabilities?: PlatformCapabilities;
  platformInfo?: PlatformInfo;
}

export interface BootstrapStatus {
  app: string;
  state: AgentState;
  daemon: {
    status: DaemonStatusMode;
    [key: string]: unknown;
  };
  simulationMode: boolean;
  dbPath: string;
  tier1Tools: string[];
  appearance: AppearanceSettings;
  platform: PlatformInfo;
}

export interface AutoStartStatus {
  enabled: boolean;
  runAsAdmin: boolean;
  startMinimized: boolean;
  exePath: string;
  needsAdminToConfigure: boolean;
  taskMatchesCurrentExe: boolean;
  visibleInTaskManager?: boolean;
}

export interface AppPreferences {
  tosAccepted: boolean;
  tosVersion: string;
  defaultAdmin: boolean;
  autoStartRequested: boolean;
  startMinimized: boolean;
  language?: string;
  autoCheckUpdates?: boolean;
  glassTheme?: string;
  deviceId?: string;
  cloudUrl?: string;
  autoSync?: boolean;
  hasCompletedTour?: boolean;
}

export interface CloudQuotaInfo {
  tier?: "guest" | "verified" | string;
  dailyLimit: number;
  usedToday: number;
  remainingToday: number;
}

export interface EmailAuthStepResponse {
  ok: boolean;
  requiresVerification: boolean;
  email?: string | null;
  cooldownSecs?: number | null;
  message?: string | null;
}

export interface CloudDeviceInfo {
  id: string;
  deviceName: string;
  osVersion: string;
  appVersion: string;
  lastSeenAt: string;
}

export interface AccountStatus {
  signedIn: boolean;
  mode: "local" | "google" | "email" | string;
  oauthConfigured: boolean;
  configuredClientIdPreview?: string | null;
  name: string;
  email?: string | null;
  picture?: string | null;
  lastSyncedAt?: string | null;
  lastSyncStatus?: string | null;
  provider?: string;
  planTier?: string;
  quota?: CloudQuotaInfo | null;
  syncRevision?: number;
  cloudUrl?: string | null;
  deviceId?: string;
  autoSync?: boolean;
  emailVerified?: boolean;
  authProvider?: "google" | "email" | "both" | "local" | string;
  credentialStorageSupported?: boolean;
  credentialStorageMessage?: string | null;
}

export interface AiProviderConfigView {
  mode: "managed" | "custom" | string;
  baseUrl: string;
  model: string;
  hasApiKey: boolean;
  apiKeyMasked: string;
  source: "aegis_cloud" | "env_direct" | "user_config" | "unconfigured" | string;
  cloudUrl?: string | null;
  timeoutSecs: number;
  maxToolIterations: number;
  storedBaseUrl?: string | null;
  storedModel?: string | null;
}

export interface FetchModelsResult {
  ok: boolean;
  models: string[];
  message: string;
}

export interface AiConnectionTestResult {
  ok: boolean;
  latencyMs: number;
  modelUsed: string;
  message: string;
}

export interface AgentSessionSnapshot {
  state: AgentState;
  isSimulation: boolean;
  activePlan: ActionPlan | null;
  traceEvents: TraceEvent[];
  lastError: string | null;
}

export interface CollectorTiming {
  name: string;
  lastMs: number;
  avgMs: number;
  samples: number;
}

export interface PerfDiagnosticsSnapshot {
  aegisRssMb: number;
  webview2RssMb: number;
  totalRssMb: number;
  webview2ProcessCount: number;
  iconCacheEntries: number;
  collectors: CollectorTiming[];
}

export interface SensorSourceDiagnostic {
  source: string;
  status: "OK" | "REQUIRES_ADMIN" | "N/A" | string;
  sensorsFound: number;
  detail: string;
}

export interface ProcessEntry {
  pid: number;
  name: string;
  memoryMb: number;
  cpuPercent: number;
  isProtected: boolean;
}

export interface DiskDriveInfo {
  mountPoint: string;
  name: string;
  fileSystem: string;
  kind: string;
  totalGb: number;
  freeGb: number;
  usedPercent: number;
}

export interface GpuDeviceInfo {
  name: string;
  vendor: string;
  utilizationPercent: number | null;
  vramUsedMb: number | null;
  vramTotalMb: number | null;
  temperatureC: number | null;
  fanPercent: number | null;
  powerWatts: number | null;
  driverVersion: string | null;
  source: string;
}

export interface PerformanceSnapshot {
  cpuBrand: string;
  cpuTotalPercent: number;
  cpuPerCore: number[];
  physicalCores: number;
  logicalCores: number;
  cpuFrequencyMhz: number;
  processCount: number;
  uptimeSeconds: number;
  ramTotalGb: number;
  ramUsedGb: number;
  ramAvailableGb: number;
  ramPercent: number;
  commitUsedGb: number;
  commitTotalGb: number;
  diskReadMbS: number;
  diskWriteMbS: number;
  disks: DiskDriveInfo[];
  gpus: GpuDeviceInfo[];
}

export interface NetworkAdapterInfo {
  name: string;
  ipv4List: string[];
  macAddress: string;
  downloadBps: number;
  uploadBps: number;
  totalReceivedBytes: number;
  totalTransmittedBytes: number;
  isActive: boolean;
}

export interface NetworkConnectionInfo {
  pid: number;
  processName: string;
  protocol: "TCP" | "UDP" | string;
  localAddr: string;
  localPort: number;
  remoteAddr: string;
  remotePort: number;
  state: string;
  serviceHint: string;
}

export interface AppNetworkUsage {
  appKey: string;
  friendlyName: string;
  processName: string;
  processCount: number;
  downloadBps: number;
  uploadBps: number;
  totalBps: number;
  downloadMbps: number;
  uploadMbps: number;
  sessionTotalMb: number;
  activeConnections: number;
  sharePercent: number;
  categoryLabel: string;
  plainStatus: string;
  iconKey?: string | null;
  iconDataUrl?: string | null;
}

export interface AppNetworkLeaderboard {
  measurementMode: "EXACT_ESTATS" | "ESTIMATED_STANDARD" | string;
  estatsTrackedConnections?: number;
  totalDownloadBps: number;
  totalUploadBps: number;
  apps: AppNetworkUsage[];
}

export interface NetworkSnapshot {
  measurementMode: "EXACT_ESTATS" | "ESTIMATED_STANDARD" | string;
  estatsTrackedConnections?: number;
  totalDownloadBps: number;
  totalUploadBps: number;
  totalReceivedBytes: number;
  totalTransmittedBytes: number;
  adapters: NetworkAdapterInfo[];
  connections: NetworkConnectionInfo[];
  appUsage: AppNetworkUsage[];
  establishedCount: number;
  listeningCount: number;
}

export interface ThermalSensor {
  id: string;
  label: string;
  rawCode?: string | null;
  category: "CPU" | "GPU" | "STORAGE" | "SYSTEM" | "FAN" | string;
  valueC: number;
  maxSafeC: number;
  status: "COOL" | "NORMAL" | "WARM" | "HOT" | string;
  source: string;
  unit: string;
}

export interface PowerStatusInfo {
  isOnBattery: boolean;
  hasBattery: boolean;
  batteryPercent: number | null;
  powerPlanName: string;
}

export interface ThermalSnapshot {
  sensors: ThermalSensor[];
  cpuTempC: number | null;
  systemTempC?: number | null;
  primaryZoneLabel?: string | null;
  gpuTempC: number | null;
  gpuName?: string | null;
  gpuUtilizationPercent?: number | null;
  diskTempC: number | null;
  insightMessage?: string | null;
  isAdmin: boolean;
  adminRecommendedReason: string | null;
  hardwareBridgeHint: string | null;
  power: PowerStatusInfo;
}

export interface DetailedProcessInfo {
  pid: number;
  parentPid: number | null;
  name: string;
  friendlyName: string;
  plainDescription: string;
  groupType: "APP" | "BACKGROUND" | "WINDOWS" | string;
  status: string;
  cpuPercent: number;
  memoryMb: number;
  diskReadKbps: number;
  diskWriteKbps: number;
  activeConnections: number;
  exePath: string | null;
  isProtected: boolean;
}

export interface ProcessesSnapshot {
  totalCount: number;
  appCount: number;
  backgroundCount: number;
  windowsCount: number;
  processes: DetailedProcessInfo[];
}

export interface GroupedAppProcess {
  appKey: string;
  friendlyName: string;
  processName: string;
  plainDescription: string;
  processCount: number;
  pids: number[];
  totalRamMb: number;
  ramSharePercent: number;
  totalCpuPercent: number;
  diskIoBps: number;
  networkBps: number;
  activeConnections: number;
  isProtected: boolean;
  severity: "HEAVY" | "MODERATE" | "LIGHT" | string;
  impactScore: number;
  plainImpactLabel: string;
  iconKey?: string | null;
  iconDataUrl?: string | null;
  children: DetailedProcessInfo[];
}

export interface GroupedProcessesSnapshot {
  totalApps: number;
  totalProcesses: number;
  totalRamGb: number;
  apps: GroupedAppProcess[];
}

export interface RamTrimResult {
  trimmedProcesses: number;
  ramBeforeGb: number;
  ramAfterGb: number;
  freedMb: number;
}

export interface RemoteActionLog {
  id: string;
  timestamp: string;
  actionType: string;
  targetLabel: string;
  success: boolean;
  message: string;
}

export interface RemoteMonitorStatus {
  running: boolean;
  port: number;
  pin: string;
  token: string;
  localUrl: string | null;
  localUrlWithToken: string | null;
  tailscaleUrl: string | null;
  publicUrl: string | null;
  publicUrlWithToken: string | null;
  tunnelState: "OFF" | "STARTING" | "CONNECTED" | "UNAVAILABLE" | "ERROR" | string;
  cloudflaredInstalled: boolean;
  connectedClients: number;
  remoteControlEnabled: boolean;
  recentActions: RemoteActionLog[];
}

export interface StartupAppEntry {
  id: string;
  name: string;
  command: string;
  location: string;
  enabled: boolean;
  impactHint: "High" | "Medium" | "Low" | string;
  canToggle: boolean;
}

export interface WindowsServiceEntry {
  serviceName: string;
  displayName: string;
  status: "RUNNING" | "STOPPED" | "PAUSED" | "PENDING" | string;
  startType: string;
  pid: number | null;
  isProtected: boolean;
  plainPurpose: string;
}

export interface StartupServicesSnapshot {
  isAdmin: boolean;
  startupApps: StartupAppEntry[];
  services: WindowsServiceEntry[];
  runningServicesCount: number;
  enabledStartupCount: number;
}

export interface DiagnosticTriggerContext {
  sourceTab: DetailsSubTab | "maintenance";
  title: string;
  summary: string;
  targetProcessName?: string;
  targetPid?: number;
  targetMemoryMb?: number;
}

export interface DbRollbackSession {
  id: string;
  createdAt: string;
  triggerTitle: string;
  category: string;
  summaryBeforeAfter: string;
  savedRamMb: number;
  savedDiskMb: number;
  actionsCount: number;
  snapshotPayloadJson: string;
  restorePointName?: string | null;
  canRollback: boolean;
  rolledBack: boolean;
  rolledBackAt?: string | null;
}

export interface DbAuditLog {
  id: string;
  createdAt: string;
  actor: string;
  toolName: string;
  tier: string;
  argsSanitized: string;
  resultSummary: string;
  success: boolean;
  durationMs: number;
}

export interface CacheTargetItem {
  id: string;
  label: string;
  plainDescription: string;
  pathSanitized: string;
  sizeMb: number;
  fileCount: number;
  riskLevel: string;
  selectedByDefault: boolean;
  requiresAdmin: boolean;
  accessible: boolean;
}

export interface CleanTargetSummary {
  id: string;
  label: string;
  freedMb: number;
  deletedFiles: number;
  skippedLockedFiles: number;
}

export interface CleanCacheResult {
  freedMb: number;
  deletedFiles: number;
  skippedLockedFiles: number;
  targetSummaries: CleanTargetSummary[];
}

export interface CrashLogEntry {
  recordId: number;
  timestamp: string;
  channel: string;
  eventId: number;
  level: string;
  providerName: string;
  appName?: string | null;
  faultingModule?: string | null;
  errorCode?: string | null;
  plainExplanation: string;
  suggestedAction: string;
  rawMessageSanitized: string;
}

export interface ProblemDeviceInfo {
  name: string;
  instanceId: string;
  deviceClass: string;
  errorCode: number;
  plainExplanation: string;
  canRestartSafely: boolean;
}

export interface KeyDriverInfo {
  category: string;
  deviceName: string;
  provider: string;
  version: string;
  driverDate: string;
  ageHint?: string | null;
}

export interface OfficialVendorLink {
  vendor: string;
  label: string;
  url: string;
  wingetHint?: string | null;
}

export interface DriverHealthReport {
  manufacturer: string;
  model: string;
  totalDevices: number;
  healthyDevices: number;
  problemDevices: ProblemDeviceInfo[];
  keyDrivers: KeyDriverInfo[];
  officialLinks: OfficialVendorLink[];
  isAdmin: boolean;
}

export interface WindowsDriverUpdateItem {
  title: string;
  driverClass: string;
  driverProvider: string;
  driverVersionDate: string;
}

export interface WindowsDriverUpdateReport {
  checkedAt: string;
  updates: WindowsDriverUpdateItem[];
  statusMessage: string;
  timedOut: boolean;
}

export interface WingetUpgradeItem {
  name: string;
  packageId: string;
  installedVersion: string;
  availableVersion: string;
  source: string;
}

export interface WingetCheckReport {
  wingetAvailable: boolean;
  items: WingetUpgradeItem[];
  statusMessage: string;
}

export interface PowerPlanInfo {
  guid: string;
  rawName: string;
  friendlyName: string;
  modeKey: "saver" | "balanced" | "performance" | "custom" | string;
  active: boolean;
}

export interface ProactiveAlertPayload {
  kind: string;
  title: string;
  message: string;
  timestamp: string;
}

export interface AppVersionInfo {
  currentVersion: string;
  isInstalledBuild: boolean;
  uninstallerPath?: string | null;
  autoUpdaterConfigured: boolean;
}

export interface AppUpdateCheckResult {
  currentVersion: string;
  latestVersion?: string | null;
  updateAvailable: boolean;
  canAutoInstall: boolean;
  source: string;
  releaseUrl?: string | null;
  downloadUrl?: string | null;
  notes?: string | null;
  summary: string;
  checkedAt: string;
}

export interface AppUpdateProgress {
  downloadedBytes: number;
  totalBytes?: number | null;
  percent: number;
  phase: "downloading" | "verifying" | "installing" | "restarting" | string;
}

export interface StorageDriveProfile {
  mount: string;
  model: string;
  kind: string;
  totalGb: number;
  freeGb: number;
  interfaceType?: string | null;
  healthStatus?: string | null;
  freePercent?: number | null;
}

export interface RamModuleInfo {
  bankLabel: string;
  capacityGb: number;
  speedMhz?: number | null;
  manufacturer: string;
  formFactor: string;
}

export interface GpuDeviceProfile {
  name: string;
  vramGb?: number | null;
  driverVersion?: string | null;
  driverDate?: string | null;
  videoProcessor?: string | null;
}

export interface DisplayProfile {
  name: string;
  widthPx: number;
  heightPx: number;
  refreshRateHz?: number | null;
  scalePercent?: number | null;
  orientation?: string | null;
}

export interface BatteryHealthInfo {
  status: string;
  chargePercent?: number | null;
  designCapacityMwh?: number | null;
  fullChargeCapacityMwh?: number | null;
  healthPercent?: number | null;
  cycleCount?: number | null;
}

export interface NetworkAdapterProfile {
  name: string;
  description: string;
  kind: "Ethernet" | "Wi-Fi" | "Virtual" | "Other" | string;
  ipv4?: string | null;
  subnetMask?: string | null;
  gateway?: string | null;
  macAddress?: string | null;
  linkSpeedMbps?: number | null;
  dnsServers: string[];
  isUp: boolean;
}

export interface HardwareProfile {
  computerName: string;
  osName: string;
  osBuild: string;
  manufacturer: string;
  model: string;
  cpuModel: string;
  cpuPhysicalCores: number;
  cpuLogicalCores: number;
  cpuBaseMhz: number;
  ramTotalGb: number;
  ramType: string;
  ramSpeedMhz?: number | null;
  ramSummary: string;
  gpuName: string;
  gpuVramGb?: number | null;
  storageDrives: StorageDriveProfile[];
  localIpv4?: string | null;
  isAdmin: boolean;
  motherboard?: string;
  biosVersion?: string;
  architecture?: string;
  ramSlotsUsed?: number | null;
  defaultGateway?: string | null;
  dnsServers?: string[];
  networkAdapters?: NetworkAdapterProfile[];
  systemType?: string;
  osArchitecture?: string;
  osDisplayVersion?: string;
  osVersionFull?: string;
  osInstallDate?: string | null;
  uptimeSeconds?: number;
  motherboardManufacturer?: string;
  motherboardProduct?: string;
  biosVendor?: string;
  biosReleaseDate?: string;
  cpuMaxMhz?: number | null;
  cpuL2CacheKb?: number | null;
  cpuL3CacheKb?: number | null;
  virtualizationEnabled?: boolean | null;
  ramInstalledGb?: number | null;
  ramSlotsTotal?: number | null;
  ramModules?: RamModuleInfo[];
  gpus?: GpuDeviceProfile[];
  displays?: DisplayProfile[];
  battery?: BatteryHealthInfo | null;
  primaryAdapterName?: string | null;
  linkSpeedMbps?: number | null;
  partialDueToStandardMode?: boolean;
  deviceId?: string | null;
  productId?: string | null;
}

export interface ChatSession {
  id: string;
  title: string;
  createdAt: string;
  updatedAt: string;
  messageCount: number;
  lastPreview: string;
}

export interface ChatToolCallRecord {
  id: string;
  toolName: string;
  tier: string;
  argsJson: string;
  outputSummary: string;
  durationMs: number;
  success: boolean;
}

export interface ChatActionPlanCard {
  status: "AWAITING_HUMAN_APPROVAL" | "EXECUTING" | "COMPLETED" | "REJECTED" | string;
  plan: ActionPlan;
}

export type ChatAttachmentKind = "image" | "video" | "document";

export interface ExtractedDocumentDto {
  fileName: string;
  extension: string;
  sizeBytes: number;
  text: string;
  preview: string;
  truncated: boolean;
  charCount: number;
  warning?: string | null;
  detail?: string | null;
}

export interface ChatAttachmentInput {
  id: string;
  kind: ChatAttachmentKind;
  fileName: string;
  mimeType: string;
  sizeBytes: number;
  previewDataUrl?: string | null;
  mediaDataUrls: string[];
  keyframePreviews?: string[];
  extractedText?: string | null;
  extractedPreview?: string | null;
  warning?: string | null;
  durationSecs?: number | null;
}

export interface ChatAttachmentMeta {
  id: string;
  kind: ChatAttachmentKind | string;
  fileName: string;
  mimeType: string;
  sizeBytes: number;
  previewDataUrl?: string | null;
  keyframePreviews?: string[];
  extractedPreview?: string | null;
  warning?: string | null;
  durationSecs?: number | null;
  keyframeCount?: number;
}

export interface ChatMessage {
  id: string;
  sessionId: string;
  role: "user" | "assistant" | "system" | string;
  content: string;
  toolCalls: ChatToolCallRecord[];
  attachments?: ChatAttachmentMeta[];
  actionPlanId?: string | null;
  actionPlan?: ChatActionPlanCard | null;
  createdAt: string;
}

export interface ChatEventPayload {
  sessionId: string;
  kind:
    | "thinking"
    | "tool_start"
    | "tool_done"
    | "plan_proposed"
    | "assistant_message"
    | "error"
    | string;
  detail?: string;
  toolName?: string;
  argsJson?: string;
  outputSummary?: string;
  durationMs?: number;
  success?: boolean;
  plan?: ChatActionPlanCard;
  message?: ChatMessage;
}

export type FleetRole = "standalone" | "server" | "client";

export interface FleetProcessLite {
  processName: string;
  friendlyName: string;
  pids: number[];
  processCount: number;
  totalRamMb: number;
  totalCpuPercent: number;
  isProtected: boolean;
}

export interface FleetNetworkAppLite {
  friendlyName: string;
  processName: string;
  downloadMbps: number;
  uploadMbps: number;
  sessionTotalMb: number;
  pids: number[];
  isProtected: boolean;
}

export interface FleetFlag {
  kind: "GAME" | "SUSPICIOUS" | "CUSTOM" | "BANDWIDTH_HOG" | "HIGH_LOAD" | string;
  appName: string;
  processName: string;
  detail: string;
  pids: number[];
}

export interface FleetCommandLog {
  id: string;
  createdAt: string;
  nodeId: string;
  nodeName: string;
  actionType: string;
  targetLabel: string;
  reason: string;
  status: string;
  resultMessage: string;
}

export interface FleetNodeSnapshot {
  nodeId: string;
  displayName: string;
  ipAddress: string;
  status: "ONLINE" | "OFFLINE" | string;
  lastSeenAt: string;
  secondsSinceSeen: number;
  healthScore: number;
  cpuPercent: number;
  ramPercent: number;
  ramUsedGb: number;
  ramTotalGb: number;
  diskFreeGb: number;
  diskFreePercent: number;
  downloadMbps: number;
  uploadMbps: number;
  highestTempC?: number | null;
  uptimeSeconds: number;
  isAdmin: boolean;
  hardware: HardwareProfile;
  topHeavyApps: FleetProcessLite[];
  topNetworkApps: FleetNetworkAppLite[];
  activeWindowTitle?: string | null;
  flags: FleetFlag[];
  isPreview: boolean;
}

export interface DiscoveredFleetServer {
  serverId: string;
  serverName: string;
  ip: string;
  port: number;
  nodeCount: number;
}

export interface FleetAdminNotice {
  id: string;
  timestamp: string;
  actionType: string;
  title: string;
  message: string;
  adminName: string;
  reason: string;
  success: boolean;
}

export interface PendingJoinRequest {
  requestId: string;
  clientId: string;
  displayName: string;
  ipAddress: string;
  deviceModel: string;
  osName: string;
  isAdmin: boolean;
  requestedAt: string;
}

export interface FleetNodeAlert {
  id: string;
  kind: "join_request" | "disconnected" | "offline" | string;
  title: string;
  message: string;
  nodeName: string;
  ipAddress: string;
  timestamp: string;
}

export interface BlockedFleetClient {
  key: string;
  label: string;
  reason: string;
  blockedAt: string;
  expiresAtUnix?: number | null;
}

export interface FleetStatusSnapshot {
  role: FleetRole;
  serverRunning: boolean;
  serverId?: string | null;
  serverName?: string | null;
  serverIp?: string | null;
  serverPort: number;
  joinCode?: string | null;
  autoRotateJoinCode: boolean;
  previewMode: boolean;
  watchlist: string[];
  nodes: FleetNodeSnapshot[];
  pendingRequests: PendingJoinRequest[];
  blockedClients: BlockedFleetClient[];
  commandLogs: FleetCommandLog[];
  clientConnected: boolean;
  clientWaitingApproval: boolean;
  clientServerName?: string | null;
  clientServerUrl?: string | null;
  clientDisplayName?: string | null;
  clientLastHeartbeatAt?: string | null;
  clientError?: string | null;
  clientAdminNotices: FleetAdminNotice[];
  localHardware?: HardwareProfile | null;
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

export type PillAnchor = "top-center" | "top-right" | "bottom-right" | "free";

export type PillMetricSlot = "clock" | "cpu" | "ram" | "network" | "thermal";

export interface PillConfig {
  enabled: boolean;
  anchor: PillAnchor;
  slots: PillMetricSlot[];
  autoCollapse: boolean;
  autoHideFullscreen: boolean;
  lastX: number | null;
  lastY: number | null;
}

export interface AegisStoreSnapshot {
  isTauriRuntime: boolean;
  platform: PlatformInfo;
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
