import { useCallback, useEffect, useState } from "react";
import {
  AlertTriangle,
  BatteryCharging,
  CheckCircle2,
  Cpu,
  ExternalLink,
  HardDrive,
  Package,
  RefreshCw,
  RotateCw,
  ShieldCheck,
  Sparkles,
  Trash2,
  Wrench,
  Zap,
} from "lucide-react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useI18n } from "../i18n/I18nContext";
import { aegisBridge } from "../services/aegisBridge";
import type {
  CacheTargetItem,
  CleanCacheResult,
  CrashLogEntry,
  DiagnosticTriggerContext,
  DriverHealthReport,
  MaintenanceSubTab,
  PlatformInfo,
  PowerPlanInfo,
  WindowsDriverUpdateReport,
  WingetCheckReport,
} from "../types/agent";

interface MaintenanceViewProps {
  platform: PlatformInfo;
  initialSubTab?: MaintenanceSubTab;
  isAdmin: boolean;
  onSubTabChange?: (tab: MaintenanceSubTab) => void;
  onAnalyzeWithAI: (ctx: DiagnosticTriggerContext) => void;
}

export function MaintenanceView({
  platform,
  initialSubTab = "cleaner",
  isAdmin,
  onSubTabChange,
  onAnalyzeWithAI,
}: MaintenanceViewProps) {
  const { lang, t } = useI18n();
  const capabilities = platform.capabilities;
  const crashDiagnosticsSupported = capabilities.crashDiagnostics;
  const driverDiagnosticsSupported = capabilities.hardwareDiagnostics;
  const wingetSupported = capabilities.packageManager;
  const [subTab, setSubTab] = useState<MaintenanceSubTab>(initialSubTab);

  useEffect(() => {
    setSubTab(initialSubTab);
  }, [initialSubTab]);

  const subTabs: Array<{ id: MaintenanceSubTab; label: string; icon: typeof Trash2 }> = [
    { id: "cleaner", label: t.maintenance.tabCleaner, icon: Trash2 },
    { id: "crashes", label: t.maintenance.tabCrashes, icon: AlertTriangle },
    { id: "drivers", label: t.maintenance.tabDrivers, icon: Cpu },
    { id: "updates", label: t.maintenance.tabUpdates, icon: Package },
  ];
  const [toast, setToast] = useState<{ kind: "ok" | "err"; text: string } | null>(null);

  // Power Plan state
  const [powerPlans, setPowerPlans] = useState<PowerPlanInfo[]>([]);
  const [powerBusy, setPowerBusy] = useState(false);

  // Cleaner state
  const [cacheItems, setCacheItems] = useState<CacheTargetItem[]>([]);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set());
  const [scanBusy, setScanBusy] = useState(false);
  const [cleanBusy, setCleanBusy] = useState(false);
  const [lastCleanResult, setLastCleanResult] = useState<CleanCacheResult | null>(null);

  // Crash Log state
  const [crashLogs, setCrashLogs] = useState<CrashLogEntry[]>([]);
  const [crashBusy, setCrashBusy] = useState(false);
  const [crashLoaded, setCrashLoaded] = useState(false);

  // Driver state
  const [driverReport, setDriverReport] = useState<DriverHealthReport | null>(null);
  const [driverBusy, setDriverBusy] = useState(false);
  const [winUpdateReport, setWinUpdateReport] = useState<WindowsDriverUpdateReport | null>(null);
  const [winUpdateBusy, setWinUpdateBusy] = useState(false);
  const [restartBusyId, setRestartBusyId] = useState<string | null>(null);

  // Winget state
  const [wingetReport, setWingetReport] = useState<WingetCheckReport | null>(null);
  const [wingetBusy, setWingetBusy] = useState(false);
  const [pkgBusyId, setPkgBusyId] = useState<string | null>(null);

  const showNotice = useCallback((kind: "ok" | "err", text: string) => {
    setToast({ kind, text });
    window.setTimeout(() => setToast(null), 5000);
  }, []);

  const loadPowerPlans = useCallback(async () => {
    if (!capabilities.powerProfiles) {
      setPowerPlans([]);
      return;
    }
    try {
      const plans = await aegisBridge.getPowerPlans();
      setPowerPlans(plans);
    } catch {
      // ignore gracefully
    }
  }, [capabilities.powerProfiles]);

  const runCacheScan = useCallback(async () => {
    setScanBusy(true);
    setLastCleanResult(null);
    try {
      const items = await aegisBridge.scanReclaimableCache();
      setCacheItems(items);
      setSelectedIds(new Set(items.filter((i) => i.selectedByDefault).map((i) => i.id)));
    } catch (err) {
      showNotice("err", err instanceof Error ? err.message : String(err));
    } finally {
      setScanBusy(false);
    }
  }, [showNotice]);

  const runCrashScan = useCallback(async () => {
    if (!crashDiagnosticsSupported) {
      setCrashLoaded(true);
      return;
    }
    setCrashBusy(true);
    try {
      const logs = await aegisBridge.readWindowsEventLogs(48, 40);
      setCrashLogs(logs);
      setCrashLoaded(true);
    } catch (err) {
      showNotice("err", err instanceof Error ? err.message : String(err));
    } finally {
      setCrashBusy(false);
    }
  }, [crashDiagnosticsSupported, showNotice]);

  const runDriverScan = useCallback(async () => {
    if (!driverDiagnosticsSupported) {
      return;
    }
    setDriverBusy(true);
    try {
      const report = await aegisBridge.checkDriverHealth();
      setDriverReport(report);
    } catch (err) {
      showNotice("err", err instanceof Error ? err.message : String(err));
    } finally {
      setDriverBusy(false);
    }
  }, [driverDiagnosticsSupported, showNotice]);

  const runWingetScan = useCallback(async () => {
    if (!wingetSupported) {
      return;
    }
    setWingetBusy(true);
    try {
      const report = await aegisBridge.checkWingetPackages();
      setWingetReport(report);
    } catch (err) {
      showNotice("err", err instanceof Error ? err.message : String(err));
    } finally {
      setWingetBusy(false);
    }
  }, [showNotice, wingetSupported]);

  useEffect(() => {
    setSubTab(initialSubTab);
  }, [initialSubTab]);

  // On-demand loading only when user enters MaintenanceView or switches sub-tab (0 idle overhead)
  useEffect(() => {
    void loadPowerPlans();
  }, [loadPowerPlans]);

  // Refresh Rust-translated strings immediately when language changes
  useEffect(() => {
    void loadPowerPlans();
    if (cacheItems.length > 0) void runCacheScan();
    if (crashLoaded) void runCrashScan();
    if (driverReport) void runDriverScan();
    if (wingetReport) void runWingetScan();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [lang]);

  useEffect(() => {
    if (subTab === "cleaner" && cacheItems.length === 0 && !scanBusy) {
      void runCacheScan();
    } else if (subTab === "crashes" && !crashLoaded && !crashBusy) {
      void runCrashScan();
    } else if (subTab === "drivers" && !driverReport && !driverBusy) {
      void runDriverScan();
    } else if (subTab === "updates" && !wingetReport && !wingetBusy) {
      void runWingetScan();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [subTab]);

  const handleSwitchPower = async (mode: "saver" | "balanced" | "performance") => {
    setPowerBusy(true);
    if (!capabilities.powerProfileMutations) {
      setPowerBusy(false);
      return;
    }
    try {
      const updated = await aegisBridge.setPowerProfile(mode);
      showNotice("ok", `${t.maintenance.powerChanged} (${updated.friendlyName})`);
      await loadPowerPlans();
    } catch (err) {
      showNotice("err", err instanceof Error ? err.message : String(err));
    } finally {
      setPowerBusy(false);
    }
  };

  const handleCleanSelected = async () => {
    const ids = Array.from(selectedIds);
    if (ids.length === 0) return;
    setCleanBusy(true);
    if (!capabilities.cacheCleanup) {
      setCleanBusy(false);
      return;
    }
    try {
      const res = await aegisBridge.cleanTempCache(ids);
      setLastCleanResult(res);
      showNotice(
        "ok",
        `${t.maintenance.cleanDone}: +${res.freedMb.toFixed(1)} MB (${res.deletedFiles} ${t.maintenance.filesDeleted}, ${res.skippedLockedFiles} ${t.maintenance.filesSkipped}).`,
      );
      await runCacheScan();
    } catch (err) {
      showNotice("err", err instanceof Error ? err.message : String(err));
    } finally {
      setCleanBusy(false);
    }
  };

  const handleCheckWinUpdateDrivers = async () => {
    setWinUpdateBusy(true);
    try {
      const rep = await aegisBridge.checkWindowsDriverUpdates();
      setWinUpdateReport(rep);
    } catch (err) {
      showNotice("err", err instanceof Error ? err.message : String(err));
    } finally {
      setWinUpdateBusy(false);
    }
  };

  const handleRestartDevice = async (instanceId: string, deviceClass: string, name: string) => {
    setRestartBusyId(instanceId);
    try {
      const msg = await aegisBridge.restartProblemDevice(instanceId, deviceClass);
      showNotice("ok", `${name}: ${msg}`);
      await runDriverScan();
    } catch (err) {
      showNotice("err", err instanceof Error ? err.message : String(err));
    } finally {
      setRestartBusyId(null);
    }
  };

  const handleWingetAction = async (packageId: string, action: "upgrade" | "repair") => {
    setPkgBusyId(`${action}:${packageId}`);
    if (!capabilities.packageMutations) {
      setPkgBusyId(null);
      return;
    }
    try {
      const msg =
        action === "upgrade"
          ? await aegisBridge.wingetUpgradePackage(packageId)
          : await aegisBridge.wingetRepairPackage(packageId);
      showNotice("ok", msg);
      if (action === "upgrade") {
        await runWingetScan();
      }
    } catch (err) {
      showNotice("err", err instanceof Error ? err.message : String(err));
    } finally {
      setPkgBusyId(null);
    }
  };

  const openExternal = (url: string) => {
    if (typeof window !== "undefined" && "__TAURI_INTERNALS__" in window) {
      void openUrl(url);
    } else {
      window.open(url, "_blank", "noopener,noreferrer");
    }
  };

  const totalSelectedMb = cacheItems
    .filter((i) => selectedIds.has(i.id))
    .reduce((acc, i) => acc + i.sizeMb, 0);
  const totalReclaimableMb = cacheItems.reduce((acc, i) => acc + i.sizeMb, 0);
  const activeMode = powerPlans.find((p) => p.active)?.modeKey ?? "balanced";

  return (
    <div className="flex flex-col gap-4 pb-6">
      {/* Top Bar: Segmented Sub-Tabs + Compact Power Plan Switcher */}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="aegis-card inline-flex flex-wrap items-center gap-1 rounded-full p-1">
          {subTabs.map((item) => {
            const Icon = item.icon;
            const active = subTab === item.id;
            return (
              <button
                key={item.id}
                type="button"
                onClick={() => {
                  setSubTab(item.id);
                  onSubTabChange?.(item.id);
                }}
                className={`inline-flex items-center gap-1.5 rounded-full px-3.5 py-1.5 text-xs font-semibold transition ${
                  active
                    ? "bg-[#141416] text-white shadow-sm"
                    : "aegis-text-secondary hover:bg-zinc-500/10"
                }`}
              >
                <Icon className="h-3.5 w-3.5" />
                {item.label}
              </button>
            );
          })}
        </div>

        {/* Compact Power Plan Switcher / native read-only profile */}
        {capabilities.powerProfiles && (
          <div className="aegis-card flex items-center gap-1 rounded-full p-1">
            <span className="aegis-text-muted hidden items-center gap-1 pl-2.5 pr-1 text-[11px] font-semibold sm:inline-flex">
              <BatteryCharging className="h-3.5 w-3.5" />
              {t.maintenance.powerLabel}
            </span>
            {capabilities.powerProfileMutations ? (
              (
                [
                  { key: "saver", label: t.common.powerSaver },
                  { key: "balanced", label: t.common.powerBalanced },
                  { key: "performance", label: t.common.powerPerformance },
                ] as const
              ).map((mode) => {
                const isAct = activeMode === mode.key;
                return (
                  <button
                    key={mode.key}
                    type="button"
                    disabled={powerBusy}
                    onClick={() => void handleSwitchPower(mode.key)}
                    className={`rounded-full px-3 py-1 text-[11px] font-semibold transition disabled:opacity-50 ${
                      isAct
                        ? "bg-[#141416] text-white"
                        : "aegis-text-secondary hover:bg-zinc-500/10"
                    }`}
                  >
                    {mode.label}
                  </button>
                );
              })
            ) : (
              <span className="aegis-text-primary rounded-full bg-zinc-500/10 px-3 py-1 text-[11px] font-semibold">
                {powerPlans.find((plan) => plan.active)?.friendlyName ?? t.platform.sourceUnavailable}
              </span>
            )}
          </div>
        )}
      </div>

      {toast && (
        <div
          className={`rounded-2xl border px-4 py-2.5 text-xs font-medium ${
            toast.kind === "ok"
              ? "border-emerald-500/30 bg-emerald-500/12 text-emerald-600"
              : "border-rose-500/30 bg-rose-500/12 text-rose-600"
          }`}
        >
          {toast.text}
        </div>
      )}

      {/* SUB-TAB 1: SAFE STORAGE & JUNK CLEANER */}
      {subTab === "cleaner" && (
        <div className="flex flex-col gap-4">
          <section className="aegis-obsidian flex flex-wrap items-center justify-between gap-4 rounded-[24px] p-5">
            <div>
              <p className="text-[11px] font-medium uppercase tracking-wider text-zinc-400">
                {t.maintenance.safeSpaceTitle}
              </p>
              <p className="mt-1 text-3xl font-semibold tracking-tight text-white tabular-nums">
                {totalReclaimableMb >= 1024
                  ? `${(totalReclaimableMb / 1024).toFixed(2)} GB`
                  : `${totalReclaimableMb.toFixed(1)} MB`}
              </p>
              <p className="mt-1 text-xs text-zinc-400">
                {capabilities.cacheCleanup ? t.maintenance.safeSpaceNote : t.platform.readOnlyMaintenance}
              </p>
            </div>
            <div className="flex flex-wrap items-center gap-2">
              <button
                type="button"
                disabled={scanBusy || cleanBusy}
                onClick={() => void runCacheScan()}
                className="inline-flex items-center gap-1.5 rounded-full bg-white/12 px-4 py-2 text-xs font-semibold text-white transition hover:bg-white/20 disabled:opacity-50"
              >
                <RefreshCw className={`h-3.5 w-3.5 ${scanBusy ? "animate-spin" : ""}`} />
                {t.maintenance.rescan}
              </button>
              <button
                type="button"
                disabled={!capabilities.cacheCleanup || cleanBusy || scanBusy || selectedIds.size === 0}
                onClick={() => void handleCleanSelected()}
                className="inline-flex items-center gap-1.5 rounded-full bg-white px-4 py-2 text-xs font-bold text-[#141416] transition hover:bg-zinc-200 disabled:opacity-45"
              >
                <Trash2 className="h-3.5 w-3.5" />
                {cleanBusy
                  ? t.maintenance.cleaning
                  : `${t.maintenance.cleanSelected} (${totalSelectedMb.toFixed(1)} MB)`}
              </button>
            </div>
          </section>

          {lastCleanResult && (
            <div className="aegis-card flex items-center gap-3 rounded-[20px] border border-emerald-500/30 p-4 text-xs">
              <CheckCircle2 className="h-5 w-5 shrink-0 text-emerald-500" />
              <div>
                <p className="aegis-text-primary font-bold">
                  {t.maintenance.cleanDone} — +{lastCleanResult.freedMb.toFixed(1)} MB
                </p>
                <p className="aegis-text-muted mt-0.5 tabular-nums">
                  {lastCleanResult.deletedFiles} {t.maintenance.filesDeleted} •{" "}
                  {lastCleanResult.skippedLockedFiles} {t.maintenance.filesSkipped}.
                </p>
              </div>
            </div>
          )}

          <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
            {cacheItems.map((item) => {
              const checked = selectedIds.has(item.id);
              return (
                <label
                  key={item.id}
                  className="aegis-card flex cursor-pointer items-start gap-3 rounded-[20px] p-4 transition hover:opacity-95"
                >
                  <input
                    type="checkbox"
                    checked={checked}
                    disabled={!capabilities.cacheCleanup}
                    onChange={(e) => {
                      setSelectedIds((prev) => {
                        const next = new Set(prev);
                        if (e.target.checked) next.add(item.id);
                        else next.delete(item.id);
                        return next;
                      });
                    }}
                    className="mt-1 h-4 w-4 accent-[#141416]"
                  />
                  <div className="min-w-0 flex-1">
                    <div className="flex items-start justify-between gap-2">
                      <p className="aegis-text-primary text-xs font-bold">{item.label}</p>
                      <span className="aegis-text-primary shrink-0 text-xs font-semibold tabular-nums">
                        {item.sizeMb.toFixed(1)} MB
                      </span>
                    </div>
                    <p className="aegis-text-secondary mt-1 text-[11px] leading-relaxed">
                      {item.plainDescription}
                    </p>
                    <div className="aegis-text-muted mt-2 flex flex-wrap items-center gap-2 text-[10px]">
                      <span className="inline-flex items-center gap-1 tabular-nums">
                        <HardDrive className="h-3 w-3" />
                        {item.fileCount} {t.maintenance.filesCount}
                      </span>
                      <span className="truncate font-mono">{item.pathSanitized}</span>
                      {item.requiresAdmin && !isAdmin && (
                        <span className="rounded-full bg-amber-500/15 px-2 py-0.5 font-semibold text-amber-600">
                          {t.common.requiresAdmin}
                        </span>
                      )}
                    </div>
                  </div>
                </label>
              );
            })}
          </div>
        </div>
      )}

      {/* SUB-TAB 2: CRASH & ERROR TIMELINE */}
      {subTab === "crashes" && (
        <div className="flex flex-col gap-4">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div>
              <h2 className="aegis-text-primary text-sm font-bold">{t.maintenance.crashTitle}</h2>
              <p className="aegis-text-muted text-xs">
                {capabilities.powershellDiagnostics ? t.maintenance.crashSub : t.platform.linuxCrashSub}
              </p>
            </div>
            {crashDiagnosticsSupported && (
              <button
                type="button"
                disabled={crashBusy}
                onClick={() => void runCrashScan()}
                className="aegis-subtle-surface aegis-text-primary inline-flex items-center gap-1.5 rounded-full px-3.5 py-1.5 text-xs font-semibold transition hover:opacity-85 disabled:opacity-50"
              >
                <RefreshCw className={`h-3.5 w-3.5 ${crashBusy ? "animate-spin" : ""}`} />
                {t.maintenance.reloadLogs}
              </button>
            )}
          </div>

          {!crashDiagnosticsSupported ? (
            <div className="aegis-card rounded-[22px] p-8 text-center text-xs aegis-text-muted">
              {t.platform.maintenanceUnavailable}
            </div>
          ) : crashBusy && !crashLoaded ? (
            <div className="aegis-card rounded-[22px] p-8 text-center text-xs aegis-text-muted">
              {t.maintenance.scanningEvents}
            </div>
          ) : crashLogs.length === 0 ? (
            <div className="aegis-card flex flex-col items-center justify-center rounded-[22px] p-10 text-center">
              <CheckCircle2 className="h-8 w-8 text-emerald-500" />
              <p className="aegis-text-primary mt-3 text-sm font-bold">
                {t.maintenance.systemStable}
              </p>
              <p className="aegis-text-muted mt-1 text-xs">{t.maintenance.noCrashes}</p>
            </div>
          ) : (
            <div className="flex flex-col gap-3">
              {crashLogs.map((ev) => (
                <article key={`${ev.channel}-${ev.recordId}`} className="aegis-card rounded-[20px] p-4">
                  <div className="flex flex-wrap items-start justify-between gap-3">
                    <div className="min-w-0 flex-1 space-y-1">
                      <div className="flex flex-wrap items-center gap-2 text-[10.5px]">
                        <span className="aegis-text-muted tabular-nums">{ev.timestamp}</span>
                        <span className="aegis-subtle-surface aegis-text-secondary rounded-full px-2 py-0.5 font-semibold">
                          {ev.channel} • ID {ev.eventId}
                        </span>
                        {ev.errorCode && (
                          <span className="rounded-full bg-rose-500/15 px-2 py-0.5 font-mono font-bold text-rose-600">
                            {ev.errorCode}
                          </span>
                        )}
                      </div>
                      <h3 className="aegis-text-primary text-xs font-bold">
                        {ev.appName || ev.providerName}
                        {ev.faultingModule ? ` — ${ev.faultingModule}` : ""}
                      </h3>
                      <p className="aegis-text-secondary text-xs leading-relaxed">
                        {ev.plainExplanation}
                      </p>
                      <p className="aegis-text-muted text-[11px]">
                        {t.maintenance.suggestedAction} {ev.suggestedAction}
                      </p>
                    </div>
                    <button
                      type="button"
                      onClick={() =>
                        onAnalyzeWithAI({
                          sourceTab: "maintenance",
                          title: `${ev.appName || ev.providerName} (ID ${ev.eventId})`,
                          summary: `${ev.plainExplanation} ${ev.errorCode ? `(${ev.errorCode})` : ""}`,
                          targetProcessName: ev.appName ?? undefined,
                        })
                      }
                      className="inline-flex shrink-0 items-center gap-1.5 rounded-full bg-[#141416] px-3.5 py-1.5 text-[11px] font-semibold text-white transition hover:bg-zinc-800"
                    >
                      <Sparkles className="h-3 w-3" />
                      {t.maintenance.analyzeWithAi}
                    </button>
                  </div>
                </article>
              ))}
            </div>
          )}
        </div>
      )}

      {/* SUB-TAB 3: UNIVERSAL DRIVER HEALTH CENTER */}
      {subTab === "drivers" && (
        <div className="flex flex-col gap-4">
          <section className="aegis-obsidian flex flex-wrap items-center justify-between gap-4 rounded-[24px] p-5">
            <div>
              <p className="text-[11px] uppercase tracking-wider text-zinc-400">
                {t.maintenance.driverTitle}
              </p>
              <h2 className="mt-1 text-lg font-bold text-white">
                {driverReport
                  ? `${driverReport.manufacturer} ${driverReport.model}`
                  : driverDiagnosticsSupported
                    ? t.maintenance.scanningDevices
                    : t.platform.driverUpdateUnavailable}
              </h2>
              {driverReport && (
                <p className="mt-1 text-xs text-zinc-300 tabular-nums">
                  {driverReport.healthyDevices} {t.maintenance.devicesHealthy} •{" "}
                  {driverReport.problemDevices.length} {t.maintenance.devicesAttention}
                </p>
              )}
            </div>
            {driverDiagnosticsSupported && (
              <div className="flex flex-wrap items-center gap-2">
                <button
                  type="button"
                  disabled={winUpdateBusy}
                  onClick={() => void handleCheckWinUpdateDrivers()}
                  className="inline-flex items-center gap-1.5 rounded-full bg-white px-4 py-2 text-xs font-bold text-[#141416] transition hover:bg-zinc-200 disabled:opacity-50"
                >
                  <RefreshCw className={`h-3.5 w-3.5 ${winUpdateBusy ? "animate-spin" : ""}`} />
                  {winUpdateBusy
                    ? t.maintenance.checkingWinUpdate
                    : capabilities.powershellDiagnostics
                      ? t.maintenance.checkWinUpdate
                      : t.platform.checkFirmware}
                </button>
                {capabilities.powershellDiagnostics && (
                  <button
                    type="button"
                    onClick={() => void aegisBridge.openWindowsUpdateOptionalDrivers()}
                    className="inline-flex items-center gap-1.5 rounded-full bg-white/12 px-4 py-2 text-xs font-semibold text-white transition hover:bg-white/20"
                  >
                    <ExternalLink className="h-3.5 w-3.5" />
                    {t.maintenance.openWinUpdate}
                  </button>
                )}
              </div>
            )}
          </section>

          {!driverDiagnosticsSupported && (
            <div className="aegis-card rounded-[22px] p-8 text-center text-xs aegis-text-muted">
              {t.platform.driverUpdateUnavailable}
            </div>
          )}

          {winUpdateReport && (
            <section className="aegis-card rounded-[20px] p-4">
              <div className="flex items-center justify-between gap-2">
                <h3 className="aegis-text-primary text-xs font-bold">
                  {capabilities.powershellDiagnostics
                    ? t.maintenance.winUpdateResult
                    : t.platform.firmwareResult}
                </h3>
                <span className="aegis-text-muted text-[10.5px] tabular-nums">
                  {winUpdateReport.checkedAt}
                </span>
              </div>
              <p className="aegis-text-secondary mt-1 text-xs">{winUpdateReport.statusMessage}</p>
              {winUpdateReport.updates.length > 0 && (
                <div className="mt-3 space-y-2">
                  {winUpdateReport.updates.map((u, idx) => (
                    <div
                      key={`${u.title}-${idx}`}
                      className="aegis-subtle-surface flex flex-wrap items-center justify-between gap-2 rounded-xl px-3 py-2 text-xs"
                    >
                      <span className="aegis-text-primary font-medium">{u.title}</span>
                      <span className="aegis-text-muted text-[10.5px]">
                        {u.driverProvider} • {u.driverVersionDate}
                      </span>
                    </div>
                  ))}
                </div>
              )}
            </section>
          )}

          {driverReport && driverReport.problemDevices.length > 0 && (
            <section className="aegis-card rounded-[20px] border border-amber-500/35 p-4">
              <h3 className="aegis-text-primary mb-2.5 flex items-center gap-1.5 text-xs font-bold">
                <AlertTriangle className="h-4 w-4 text-amber-500" />
                {t.maintenance.problemDevicesTitle}
              </h3>
              <div className="space-y-2.5">
                {driverReport.problemDevices.map((dev) => (
                  <div
                    key={dev.instanceId}
                    className="aegis-subtle-surface flex flex-wrap items-center justify-between gap-3 rounded-2xl p-3"
                  >
                    <div className="min-w-0 flex-1">
                      <p className="aegis-text-primary text-xs font-bold">
                        {dev.name}{" "}
                        <span className="rounded bg-rose-500/15 px-1.5 py-0.5 text-[10px] text-rose-600">
                          Code {dev.errorCode}
                        </span>
                      </p>
                      <p className="aegis-text-secondary mt-0.5 text-[11px]">
                        {dev.plainExplanation}
                      </p>
                    </div>
                    {dev.canRestartSafely && capabilities.hardwareMutations && (
                      <button
                        type="button"
                        disabled={!isAdmin || restartBusyId === dev.instanceId}
                        onClick={() =>
                          void handleRestartDevice(dev.instanceId, dev.deviceClass, dev.name)
                        }
                        className="inline-flex shrink-0 items-center gap-1.5 rounded-full bg-[#141416] px-3 py-1.5 text-[11px] font-semibold text-white disabled:opacity-40"
                      >
                        <RotateCw className="h-3 w-3" />
                        {t.maintenance.restartDevice}
                      </button>
                    )}
                  </div>
                ))}
              </div>
            </section>
          )}

          {driverReport && (
            <div className="grid grid-cols-1 gap-4 xl:grid-cols-12">
              <section className="aegis-card overflow-x-auto rounded-[20px] p-4 xl:col-span-8">
                <div className="mb-3 flex items-center justify-between gap-2">
                  <h3 className="aegis-text-primary text-xs font-bold">
                    {t.maintenance.keyDriversTitle}
                  </h3>
                  <button
                    type="button"
                    disabled={driverBusy}
                    onClick={() => void runDriverScan()}
                    className="aegis-text-muted inline-flex items-center gap-1 text-[11px] font-semibold hover:opacity-80"
                  >
                    <RefreshCw className={`h-3 w-3 ${driverBusy ? "animate-spin" : ""}`} />
                    {t.common.refresh}
                  </button>
                </div>
                <table className="w-full min-w-[520px] text-left text-xs">
                  <thead>
                    <tr className="aegis-text-muted border-b border-zinc-500/15 text-[10.5px]">
                      <th className="pb-2 font-semibold">{t.maintenance.colCategory}</th>
                      <th className="pb-2 font-semibold">{t.maintenance.colDevice}</th>
                      <th className="pb-2 font-semibold">{t.maintenance.colVersion}</th>
                      <th className="pb-2 font-semibold">{t.maintenance.colDate}</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-zinc-500/10">
                    {driverReport.keyDrivers.map((d, idx) => (
                      <tr key={`${d.category}-${d.deviceName}-${idx}`}>
                        <td className="aegis-text-muted py-2.5 pr-3 text-[11px] font-medium">
                          {d.category}
                        </td>
                        <td className="aegis-text-primary py-2.5 pr-3 font-medium">
                          {d.deviceName}
                          <span className="aegis-text-muted block text-[10px]">{d.provider}</span>
                        </td>
                        <td className="aegis-text-secondary py-2.5 pr-3 font-mono text-[11px]">
                          {d.version}
                        </td>
                        <td className="py-2.5 text-[11px] tabular-nums">
                          <span className="aegis-text-secondary">{d.driverDate}</span>
                          {d.ageHint && (
                            <span className="aegis-text-muted block text-[10px]">{d.ageHint}</span>
                          )}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </section>

              <section className="aegis-card flex flex-col gap-2.5 rounded-[20px] p-4 xl:col-span-4">
                <h3 className="aegis-text-primary flex items-center gap-1.5 text-xs font-bold">
                  <ShieldCheck className="h-4 w-4 text-emerald-500" />
                  {t.maintenance.officialLinksTitle}
                </h3>
                <p className="aegis-text-muted text-[11px] leading-relaxed">
                  {t.maintenance.officialLinksNote}
                </p>
                {driverReport.officialLinks.length === 0 ? (
                  <p className="aegis-text-muted text-[11px]">
                    {t.maintenance.officialLinksFallback}
                  </p>
                ) : (
                  driverReport.officialLinks.map((lnk) => (
                    <button
                      key={lnk.url}
                      type="button"
                      onClick={() => openExternal(lnk.url)}
                      className="aegis-subtle-surface flex items-center justify-between gap-2 rounded-xl px-3 py-2.5 text-left text-xs transition hover:opacity-85"
                    >
                      <span className="min-w-0">
                        <span className="aegis-text-primary block truncate font-semibold">
                          {lnk.vendor}
                        </span>
                        <span className="aegis-text-muted block truncate text-[10.5px]">
                          {lnk.label}
                        </span>
                      </span>
                      <ExternalLink className="aegis-text-muted h-3.5 w-3.5 shrink-0" />
                    </button>
                  ))
                )}
              </section>
            </div>
          )}
        </div>
      )}

      {/* SUB-TAB 4: WINGET APP UPDATER & REPAIR */}
      {subTab === "updates" && (
        <div className="flex flex-col gap-4">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div>
              <h2 className="aegis-text-primary text-sm font-bold">
                {capabilities.winget ? t.maintenance.wingetTitle : t.platform.packageUpdatesTitle}
              </h2>
              <p className="aegis-text-muted text-xs">
                {wingetSupported
                  ? wingetReport?.statusMessage ?? ""
                  : t.platform.wingetUnavailable}
              </p>
            </div>
            {wingetSupported && (
              <button
                type="button"
                disabled={wingetBusy}
                onClick={() => void runWingetScan()}
                className="aegis-subtle-surface aegis-text-primary inline-flex items-center gap-1.5 rounded-full px-3.5 py-1.5 text-xs font-semibold transition hover:opacity-85 disabled:opacity-50"
              >
                <RefreshCw className={`h-3.5 w-3.5 ${wingetBusy ? "animate-spin" : ""}`} />
                {capabilities.winget ? t.maintenance.wingetRecheck : t.platform.recheckPackages}
              </button>
            )}
          </div>

          {!wingetSupported ? (
            <div className="aegis-card rounded-[22px] p-8 text-center text-xs aegis-text-muted">
              {t.platform.wingetUnavailable}
            </div>
          ) : wingetBusy && !wingetReport ? (
            <div className="aegis-card rounded-[22px] p-8 text-center text-xs aegis-text-muted">
              {t.maintenance.wingetScanning}
            </div>
          ) : wingetReport && !wingetReport.wingetAvailable ? (
            <div className="aegis-card rounded-[22px] p-8 text-center text-xs aegis-text-muted">
              {wingetReport.statusMessage}
            </div>
          ) : wingetReport && wingetReport.items.length === 0 ? (
            <div className="aegis-card flex flex-col items-center justify-center rounded-[22px] p-10 text-center">
              <Zap className="h-7 w-7 text-emerald-500" />
              <p className="aegis-text-primary mt-3 text-sm font-bold">
                {t.maintenance.allUpToDate}
              </p>
              <p className="aegis-text-muted mt-1 text-xs">{wingetReport.statusMessage}</p>
            </div>
          ) : (
            <div className="flex flex-col gap-2.5">
              {wingetReport?.items.map((pkg) => {
                const upBusy = pkgBusyId === `upgrade:${pkg.packageId}`;
                const repBusy = pkgBusyId === `repair:${pkg.packageId}`;
                return (
                  <div
                    key={pkg.packageId}
                    className="aegis-card flex flex-wrap items-center justify-between gap-3 rounded-[20px] p-4"
                  >
                    <div className="min-w-0">
                      <p className="aegis-text-primary text-xs font-bold">{pkg.name}</p>
                      <p className="aegis-text-muted font-mono text-[10.5px]">{pkg.packageId}</p>
                      <p className="aegis-text-secondary mt-1 text-[11px] tabular-nums">
                        {pkg.installedVersion} →{" "}
                        <strong className="text-emerald-600">{pkg.availableVersion}</strong>
                      </p>
                    </div>
                    <div className="flex shrink-0 items-center gap-2">
                      <span className="aegis-text-muted text-[11px]">{pkg.source}</span>
                      {capabilities.packageMutations && (
                        <>
                          <button
                            type="button"
                            disabled={Boolean(pkgBusyId)}
                            onClick={() => void handleWingetAction(pkg.packageId, "repair")}
                            className="aegis-subtle-surface aegis-text-primary inline-flex items-center gap-1 rounded-full px-3 py-1.5 text-[11px] font-semibold disabled:opacity-45"
                          >
                            <Wrench className="h-3 w-3" />
                            {repBusy ? t.maintenance.repairing : t.maintenance.repair}
                          </button>
                          <button
                            type="button"
                            disabled={Boolean(pkgBusyId)}
                            onClick={() => void handleWingetAction(pkg.packageId, "upgrade")}
                            className="inline-flex items-center gap-1 rounded-full bg-[#141416] px-3.5 py-1.5 text-[11px] font-semibold text-white transition hover:bg-zinc-800 disabled:opacity-45"
                          >
                            <RefreshCw className={`h-3 w-3 ${upBusy ? "animate-spin" : ""}`} />
                            {upBusy ? t.maintenance.updating : t.maintenance.update}
                          </button>
                        </>
                      )}
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </div>
      )}
    </div>
  );
}
