import { Fragment, memo, useEffect, useMemo, useState, type Dispatch, type SetStateAction } from "react";
import {
  ChevronDown,
  ChevronRight,
  FolderOpen,
  Layers,
  List,
  Lock,
  OctagonX,
  RotateCw,
  Search,
  ShieldAlert,
} from "lucide-react";
import { useI18n } from "../../i18n/I18nContext";
import { aegisBridge } from "../../services/aegisBridge";
import type {
  DetailedProcessInfo,
  GroupedAppProcess,
  GroupedProcessesSnapshot,
  ProcessesSnapshot,
} from "../../types/agent";
import { formatDiskRate } from "./formatters";

interface ProcessesSubTabProps {
  data: ProcessesSnapshot | null;
  groupedData?: GroupedProcessesSnapshot | null;
  onOpenLocation: (pid: number) => void;
  onTerminateProcess: (pid: number, name: string) => void;
  onTerminateGroup: (processName: string, pids: number[]) => void;
  onRestartProcess: (pid: number, name: string) => void;
  extractExeIcons?: boolean;
}

type GroupFilter = "ALL" | "APP" | "BACKGROUND" | "WINDOWS";
type GroupedSortKey = "impact" | "ram" | "cpu" | "network" | "disk";
type FlatSortKey = "memoryMb" | "cpuPercent" | "disk" | "name";

function ProcessesSubTabInner({
  data,
  groupedData = null,
  onOpenLocation,
  onTerminateProcess,
  onTerminateGroup,
  onRestartProcess,
  extractExeIcons = true,
}: ProcessesSubTabProps) {
  const { t } = useI18n();
  const [iconMap, setIconMap] = useState<Record<string, string>>({});
  const [viewMode, setViewMode] = useState<"grouped" | "flat">("grouped");
  const [query, setQuery] = useState("");
  const [groupFilter, setGroupFilter] = useState<GroupFilter>("ALL");
  const [groupedSort, setGroupedSort] = useState<GroupedSortKey>("impact");
  const [flatSort, setFlatSort] = useState<FlatSortKey>("memoryMb");
  const [expandedApps, setExpandedApps] = useState<Record<string, boolean>>({});
  const [confirmKill, setConfirmKill] = useState<DetailedProcessInfo | null>(null);
  const [confirmKillGroup, setConfirmKillGroup] = useState<GroupedAppProcess | null>(null);
  const [visibleLimit, setVisibleLimit] = useState<number>(40);

  useEffect(() => {
    if (!extractExeIcons || !groupedData) return;
    const keys = groupedData.apps
      .slice(0, 20)
      .map((app) => app.iconKey)
      .filter((key): key is string => Boolean(key));
    if (keys.length === 0) return;
    let cancelled = false;
    void aegisBridge.getAppIconsBatch(keys).then((icons) => {
      if (cancelled) return;
      setIconMap((prev) => {
        const next = { ...prev };
        icons.forEach((value, key) => {
          next[key] = value;
        });
        return next;
      });
    });
    return () => {
      cancelled = true;
    };
  }, [extractExeIcons, groupedData]);

  const filteredGrouped = useMemo(() => {
    if (!groupedData) return [];
    const q = query.trim().toLowerCase();
    return groupedData.apps
      .filter(
        (app) =>
          !q ||
          app.friendlyName.toLowerCase().includes(q) ||
          app.processName.toLowerCase().includes(q) ||
          app.plainDescription.toLowerCase().includes(q) ||
          app.pids.some((pid) => String(pid).includes(q)),
      )
      .sort((a, b) => {
        if (groupedSort === "ram") return b.totalRamMb - a.totalRamMb;
        if (groupedSort === "cpu") return b.totalCpuPercent - a.totalCpuPercent;
        if (groupedSort === "network") return b.networkBps - a.networkBps;
        if (groupedSort === "disk") return b.diskIoBps - a.diskIoBps;
        return b.impactScore - a.impactScore;
      });
  }, [groupedData, groupedSort, query]);

  const filteredFlat = useMemo(() => {
    if (!data) return [];
    const q = query.trim().toLowerCase();
    return data.processes
      .filter((p) => (groupFilter === "ALL" ? true : p.groupType === groupFilter))
      .filter(
        (p) =>
          !q ||
          p.name.toLowerCase().includes(q) ||
          p.friendlyName.toLowerCase().includes(q) ||
          p.plainDescription.toLowerCase().includes(q) ||
          String(p.pid).includes(q),
      )
      .sort((a, b) => {
        if (flatSort === "cpuPercent") return b.cpuPercent - a.cpuPercent;
        if (flatSort === "disk") {
          return b.diskReadKbps + b.diskWriteKbps - (a.diskReadKbps + a.diskWriteKbps);
        }
        if (flatSort === "name") return a.friendlyName.localeCompare(b.friendlyName);
        return b.memoryMb - a.memoryMb;
      });
  }, [data, flatSort, groupFilter, query]);

  const maxGroupedMetric = useMemo(() => {
    if (filteredGrouped.length === 0) return 1;
    const vals = filteredGrouped.map((a) => {
      if (groupedSort === "ram") return a.totalRamMb;
      if (groupedSort === "cpu") return a.totalCpuPercent;
      if (groupedSort === "network") return a.networkBps;
      if (groupedSort === "disk") return a.diskIoBps;
      return a.impactScore;
    });
    return Math.max(1, ...vals);
  }, [filteredGrouped, groupedSort]);

  if (!data && !groupedData) {
    return (
      <div className="aegis-card flex min-h-[280px] items-center justify-center rounded-[24px] p-8 text-xs aegis-text-muted">
        {t.common.loading}
      </div>
    );
  }

  const toggleExpand = (appKey: string) => {
    setExpandedApps((prev) => ({ ...prev, [appKey]: !prev[appKey] }));
  };

  return (
    <div className="flex flex-col gap-4">
      <div className="aegis-card flex flex-col gap-3 rounded-[24px] p-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="aegis-subtle-surface flex min-w-[220px] flex-1 items-center gap-2 rounded-full px-3.5 py-2">
            <Search className="aegis-text-muted h-3.5 w-3.5 shrink-0" />
            <input
              type="text"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder={t.details.searchProcesses}
              className="aegis-text-primary w-full bg-transparent text-xs outline-none placeholder:text-zinc-400"
            />
          </div>

          <div className="aegis-subtle-surface inline-flex rounded-full p-1 text-[11px] font-semibold">
            <button
              type="button"
              onClick={() => setViewMode("grouped")}
              className={`inline-flex items-center gap-1.5 rounded-full px-3 py-1 transition ${
                viewMode === "grouped"
                  ? "bg-[#141416] text-white"
                  : "aegis-text-secondary"
              }`}
            >
              <Layers className="h-3 w-3" />
              {t.details.groupedCount.replace("{count}", String(groupedData?.totalApps ?? 0))}
            </button>
            <button
              type="button"
              onClick={() => setViewMode("flat")}
              className={`inline-flex items-center gap-1.5 rounded-full px-3 py-1 transition ${
                viewMode === "flat"
                  ? "bg-[#141416] text-white"
                  : "aegis-text-secondary"
              }`}
            >
              <List className="h-3 w-3" />
              {t.details.allPids.replace("{count}", String(data?.totalCount ?? 0))}
            </button>
          </div>
        </div>

        <div className="flex flex-wrap items-center justify-between gap-2">
          {viewMode === "grouped" ? (
            <div className="flex flex-wrap items-center gap-1.5 text-[11px]">
              <span className="aegis-text-muted mr-1">{t.details.sortBy}</span>
              {(
                [
                  { id: "impact", label: t.details.sortHeaviest },
                  { id: "ram", label: "RAM" },
                  { id: "cpu", label: "CPU" },
                  { id: "network", label: "Internet (Mbps)" },
                  { id: "disk", label: "Disk" },
                ] as const
              ).map((s) => (
                <button
                  key={s.id}
                  type="button"
                  onClick={() => setGroupedSort(s.id)}
                  className={`rounded-full px-3 py-1 font-semibold transition ${
                    groupedSort === s.id
                      ? "bg-[#141416] text-white"
                      : "aegis-subtle-surface aegis-text-secondary"
                  }`}
                >
                  {s.label}
                </button>
              ))}
            </div>
          ) : (
            <>
              <div className="flex flex-wrap items-center gap-1.5">
                {(
                  [
                    { id: "ALL", label: `All (${data?.totalCount ?? 0})` },
                    { id: "APP", label: `Apps (${data?.appCount ?? 0})` },
                    { id: "BACKGROUND", label: `Background (${data?.backgroundCount ?? 0})` },
                    { id: "WINDOWS", label: `Windows (${data?.windowsCount ?? 0})` },
                  ] as const
                ).map((tab) => (
                  <button
                    key={tab.id}
                    type="button"
                    onClick={() => setGroupFilter(tab.id)}
                    className={`rounded-full px-3 py-1 text-[11px] font-semibold transition ${
                      groupFilter === tab.id
                        ? "bg-[#141416] text-white"
                        : "aegis-subtle-surface aegis-text-secondary"
                    }`}
                  >
                    {tab.label}
                  </button>
                ))}
              </div>
              <div className="flex items-center gap-1.5 text-[11px]">
                <span className="aegis-text-muted">Sort:</span>
                {(
                  [
                    { id: "memoryMb", label: "RAM" },
                    { id: "cpuPercent", label: "CPU" },
                    { id: "disk", label: "Disk" },
                    { id: "name", label: "Name" },
                  ] as const
                ).map((s) => (
                  <button
                    key={s.id}
                    type="button"
                    onClick={() => setFlatSort(s.id)}
                    className={`rounded-full px-2.5 py-1 font-semibold transition ${
                      flatSort === s.id
                        ? "bg-[#141416] text-white"
                        : "aegis-subtle-surface aegis-text-secondary"
                    }`}
                  >
                    {s.label}
                  </button>
                ))}
              </div>
            </>
          )}
        </div>
      </div>

      {viewMode === "grouped" ? (
        <div className="aegis-card overflow-hidden rounded-[24px]">
          <div className="aegis-scroll max-h-[500px] overflow-x-auto overflow-y-auto">
            <table className="w-full min-w-[760px] text-left text-xs">
              <thead className="sticky top-0 z-10 border-b border-zinc-500/15 bg-zinc-500/10 backdrop-blur-md">
                <tr className="aegis-text-muted text-[10px] font-bold tracking-wider uppercase">
                  <th className="px-4 py-3">Application (Grouped)</th>
                  <th className="px-3 py-3 text-right">RAM</th>
                  <th className="px-3 py-3 text-right">CPU</th>
                  <th className="px-3 py-3 text-right">Internet</th>
                  <th className="px-3 py-3 text-right">Disk I/O</th>
                  <th className="px-4 py-3 text-right">Actions</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-zinc-500/10">
                {filteredGrouped.slice(0, visibleLimit).map((app) => (
                  <GroupedAppRow
                    key={app.appKey}
                    app={app}
                    iconSrc={
                      extractExeIcons && app.iconKey
                        ? iconMap[app.iconKey] ?? aegisBridge.getCachedIcon(app.iconKey)
                        : null
                    }
                    isExpanded={Boolean(expandedApps[app.appKey])}
                    groupedSort={groupedSort}
                    maxGroupedMetric={maxGroupedMetric}
                    processCountLabel={t.details.processCount}
                    thisAppLabel={t.details.aegisThisApp}
                    protectedRuntimeLabel={t.details.protectedAegisRuntime}
                    connShort={t.details.connShort}
                    onToggleExpand={toggleExpand}
                    onOpenLocation={onOpenLocation}
                    onRestartProcess={onRestartProcess}
                    onConfirmKillGroup={setConfirmKillGroup}
                    onConfirmKill={setConfirmKill}
                  />
                ))}
              </tbody>
            </table>
          </div>
          {filteredGrouped.length > visibleLimit && (
            <div className="flex items-center justify-center gap-2 border-t border-zinc-500/12 p-3">
              <button
                type="button"
                onClick={() => setVisibleLimit(filteredGrouped.length)}
                className="aegis-subtle-surface aegis-text-primary rounded-full px-4 py-1.5 text-xs font-semibold transition hover:opacity-85"
              >
                {t.details.showAllCount.replace("{count}", String(filteredGrouped.length))}
              </button>
              <button
                type="button"
                onClick={() => setVisibleLimit(filteredGrouped.length)}
                className="aegis-text-secondary rounded-full px-3 py-1.5 text-xs font-semibold hover:underline"
              >
                {t.details.showAll}
              </button>
            </div>
          )}
        </div>
      ) : (
        <div className="aegis-card overflow-hidden rounded-[24px]">
          <div className="aegis-scroll max-h-[480px] overflow-x-auto overflow-y-auto">
            <table className="w-full min-w-[720px] text-left text-xs">
              <thead className="sticky top-0 z-10 border-b border-zinc-500/15 bg-zinc-500/10 backdrop-blur-md">
                <tr className="aegis-text-muted text-[10px] font-bold tracking-wider uppercase">
                  <th className="px-4 py-3">Application / Description</th>
                  <th className="px-3 py-3 text-right">CPU</th>
                  <th className="px-3 py-3 text-right">RAM</th>
                  <th className="px-3 py-3 text-right">Disk I/O</th>
                  <th className="px-3 py-3 text-right">Net</th>
                  <th className="px-4 py-3 text-right">Safe Actions</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-zinc-500/10">
                {filteredFlat.slice(0, visibleLimit).map((proc) => {
                  const diskTotal = proc.diskReadKbps + proc.diskWriteKbps;
                  return (
                    <tr
                      key={`${proc.pid}-${proc.name}`}
                      className="transition hover:bg-zinc-500/6"
                    >
                      <td className="max-w-[330px] px-4 py-2.5">
                        <div className="flex items-center gap-2">
                          <span className="aegis-text-primary truncate font-semibold">
                            {proc.friendlyName}
                          </span>
                          <span className="aegis-text-muted font-mono text-[10px]">
                            {proc.name} #{proc.pid}
                          </span>
                          {proc.isProtected && (
                            <span
                              title="Protected by Protected System Denylist"
                              className="inline-flex items-center gap-1 rounded-full border border-zinc-500/25 bg-zinc-500/10 px-2 py-0.5 text-[9px] font-bold text-zinc-500"
                            >
                              <Lock className="h-2.5 w-2.5" />
                              Protected
                            </span>
                          )}
                        </div>
                        <p className="aegis-text-muted mt-0.5 truncate text-[11px]">
                          {proc.plainDescription}
                        </p>
                      </td>

                      <td className="aegis-text-primary px-3 py-2.5 text-right font-semibold tabular-nums">
                        {proc.cpuPercent.toFixed(1)}%
                      </td>
                      <td className="aegis-text-primary px-3 py-2.5 text-right font-bold tabular-nums">
                        {proc.memoryMb >= 1024
                          ? `${(proc.memoryMb / 1024).toFixed(2)} GB`
                          : `${proc.memoryMb.toFixed(0)} MB`}
                      </td>
                      <td className="aegis-text-secondary px-3 py-2.5 text-right tabular-nums">
                        {diskTotal > 0 ? formatDiskRate(diskTotal * 1024) : "—"}
                      </td>
                      <td className="aegis-text-secondary px-3 py-2.5 text-right tabular-nums">
                        {proc.activeConnections > 0 ? `${proc.activeConnections} ${t.details.connShort}` : "—"}
                      </td>

                      <td className="px-4 py-2.5">
                        <div className="flex items-center justify-end gap-1.5">
                          <button
                            type="button"
                            onClick={() => onOpenLocation(proc.pid)}
                            title="Open File Location"
                            className="aegis-subtle-surface aegis-text-secondary inline-flex h-7 w-7 items-center justify-center rounded-full transition hover:opacity-80"
                          >
                            <FolderOpen className="h-3.5 w-3.5" />
                          </button>

                          {(!proc.isProtected || proc.name.toLowerCase() === "explorer.exe") &&
                            proc.name.toLowerCase() !== "aegis-pc.exe" &&
                            !proc.isSelfRuntime && (
                              <button
                                type="button"
                                onClick={() => onRestartProcess(proc.pid, proc.name)}
                                title={`Restart ${proc.friendlyName}`}
                                className="aegis-subtle-surface aegis-text-primary inline-flex h-7 w-7 items-center justify-center rounded-full transition hover:bg-sky-500/20 hover:text-sky-500"
                              >
                                <RotateCw className="h-3.5 w-3.5" />
                              </button>
                            )}

                          <button
                            type="button"
                            disabled={proc.isProtected || proc.isSelfRuntime}
                            onClick={() => setConfirmKill(proc)}
                            title={
                              proc.isSelfRuntime
                                ? t.details.protectedAegisRuntime
                                : proc.isProtected
                                  ? "Protected Windows process cannot be stopped"
                                  : "End Task"
                            }
                            className="inline-flex h-7 w-7 items-center justify-center rounded-full border border-rose-500/25 bg-rose-500/10 text-rose-500 transition hover:bg-rose-500 hover:text-white disabled:cursor-not-allowed disabled:opacity-30"
                          >
                            <OctagonX className="h-3.5 w-3.5" />
                          </button>
                        </div>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
          {filteredFlat.length > visibleLimit && (
            <div className="flex items-center justify-center border-t border-zinc-500/12 p-3">
              <button
                type="button"
                onClick={() => setVisibleLimit(filteredFlat.length)}
                className="aegis-subtle-surface aegis-text-primary rounded-full px-4 py-1.5 text-xs font-semibold transition hover:opacity-85"
              >
                {t.details.showAllCount.replace("{count}", String(filteredFlat.length))}
              </button>
            </div>
          )}
        </div>
      )}

      {/* Explicit End Task Confirmation Modal (Single PID or Grouped App) */}
      {confirmKillGroup && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/30 p-4 backdrop-blur-sm"
          onClick={() => setConfirmKillGroup(null)}
        >
          <div
            className="aegis-sticky-glass w-full max-w-md rounded-[24px] p-5"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-start gap-3">
              <div className="flex h-10 w-10 shrink-0 items-center justify-center rounded-2xl bg-rose-500/15 text-rose-500">
                <ShieldAlert className="h-5 w-5" />
              </div>
              <div>
                <h3 className="aegis-text-primary text-sm font-bold">
                  End Task: {confirmKillGroup.friendlyName}
                </h3>
                <p className="aegis-text-secondary mt-1 text-xs leading-relaxed">
                  Close all <strong>{confirmKillGroup.processCount}</strong> processes of{" "}
                  <strong>{confirmKillGroup.processName}</strong> (
                  <strong>
                    {confirmKillGroup.totalRamMb >= 1024
                      ? `${(confirmKillGroup.totalRamMb / 1024).toFixed(2)} GB`
                      : `${Math.round(confirmKillGroup.totalRamMb)} MB`}
                  </strong>{" "}
                  RAM). Unsaved work in this app may be lost.
                </p>
              </div>
            </div>

            <div className="mt-4 flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setConfirmKillGroup(null)}
                className="aegis-subtle-surface aegis-text-primary rounded-full px-4 py-1.5 text-xs font-semibold"
              >
                Cancel
              </button>
              <button
                type="button"
                onClick={() => {
                  const target = confirmKillGroup;
                  setConfirmKillGroup(null);
                  onTerminateGroup(target.processName, target.pids);
                }}
                className="rounded-full bg-rose-600 px-4 py-1.5 text-xs font-semibold text-white transition hover:bg-rose-700"
              >
                End All Processes
              </button>
            </div>
          </div>
        </div>
      )}

      {confirmKill && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/30 p-4 backdrop-blur-sm"
          onClick={() => setConfirmKill(null)}
        >
          <div
            className="aegis-sticky-glass w-full max-w-md rounded-[24px] p-5"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-start gap-3">
              <div className="flex h-10 w-10 shrink-0 items-center justify-center rounded-2xl bg-rose-500/15 text-rose-500">
                <ShieldAlert className="h-5 w-5" />
              </div>
              <div>
                <h3 className="aegis-text-primary text-sm font-bold">
                  {t.details.confirmEndTask.replace("{name}", confirmKill.friendlyName)}
                </h3>
                <p className="aegis-text-secondary mt-1 text-xs leading-relaxed">
                  End task for <strong>{confirmKill.name}</strong> (PID{" "}
                  <span className="tabular-nums">{confirmKill.pid}</span>) using{" "}
                  <strong>{confirmKill.memoryMb.toFixed(0)} MB RAM</strong>. Unsaved data in this app
                  may be lost.
                </p>
              </div>
            </div>

            <div className="mt-4 flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setConfirmKill(null)}
                className="aegis-subtle-surface aegis-text-primary rounded-full px-4 py-1.5 text-xs font-semibold"
              >
                Cancel
              </button>
              <button
                type="button"
                onClick={() => {
                  const target = confirmKill;
                  setConfirmKill(null);
                  onTerminateProcess(target.pid, target.name);
                }}
                className="rounded-full bg-rose-600 px-4 py-1.5 text-xs font-semibold text-white transition hover:bg-rose-700"
              >
                Yes, End Task
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

export const ProcessesSubTab = memo(ProcessesSubTabInner);

function severityBadge(severity: string) {
  if (severity === "HEAVY") {
    return {
      label: "Heavy",
      cls: "border border-rose-500/30 bg-rose-500/12 text-rose-600",
      bar: "bg-rose-500",
    };
  }
  if (severity === "MODERATE") {
    return {
      label: "Moderate",
      cls: "border border-amber-500/30 bg-amber-500/14 text-amber-700",
      bar: "bg-amber-500",
    };
  }
  return {
    label: "Light",
    cls: "border border-emerald-500/25 bg-emerald-500/12 text-emerald-700",
    bar: "bg-zinc-500",
  };
}

const GroupedAppRow = memo(function GroupedAppRow({
  app,
  iconSrc,
  isExpanded,
  groupedSort,
  maxGroupedMetric,
  processCountLabel,
  thisAppLabel,
  protectedRuntimeLabel,
  connShort,
  onToggleExpand,
  onOpenLocation,
  onRestartProcess,
  onConfirmKillGroup,
  onConfirmKill,
}: {
  app: GroupedAppProcess;
  iconSrc: string | null;
  isExpanded: boolean;
  groupedSort: GroupedSortKey;
  maxGroupedMetric: number;
  processCountLabel: string;
  thisAppLabel: string;
  protectedRuntimeLabel: string;
  connShort: string;
  onToggleExpand: (appKey: string) => void;
  onOpenLocation: (pid: number) => void;
  onRestartProcess: (pid: number, name: string) => void;
  onConfirmKillGroup: Dispatch<SetStateAction<GroupedAppProcess | null>>;
  onConfirmKill: Dispatch<SetStateAction<DetailedProcessInfo | null>>;
}) {
  const sev = severityBadge(app.severity);
  const currentVal =
    groupedSort === "ram"
      ? app.totalRamMb
      : groupedSort === "cpu"
        ? app.totalCpuPercent
        : groupedSort === "network"
          ? app.networkBps
          : groupedSort === "disk"
            ? app.diskIoBps
            : app.impactScore;
  const barPct = Math.max(4, Math.min(100, (currentVal / maxGroupedMetric) * 100));
  const netMbps = (app.networkBps * 8) / 1_000_000;
  const primaryChild = app.children[0];

  return (
    <Fragment>
      <tr className="transition hover:bg-zinc-500/6">
        <td className="max-w-[360px] px-4 py-3">
          <div className="flex items-start gap-2">
            <button
              type="button"
              onClick={() => onToggleExpand(app.appKey)}
              className="aegis-text-muted mt-0.5 shrink-0 rounded p-0.5 hover:bg-zinc-500/15"
              aria-label="Expand sub-processes"
            >
              {isExpanded ? (
                <ChevronDown className="h-3.5 w-3.5" />
              ) : (
                <ChevronRight className="h-3.5 w-3.5" />
              )}
            </button>
            {iconSrc ? (
              <img src={iconSrc} alt="" className="mt-0.5 h-4 w-4 shrink-0 rounded-sm" />
            ) : null}
            <div className="min-w-0 flex-1">
              <div className="flex flex-wrap items-center gap-1.5">
                <span className="aegis-text-primary truncate font-semibold">
                  {app.isSelfRuntime ? thisAppLabel : app.friendlyName}
                </span>
                <span className="aegis-text-muted font-mono text-[10px]">
                  ({processCountLabel.replace("{count}", String(app.processCount))})
                </span>
                <span className={`rounded-full px-2 py-0.5 text-[9px] font-bold ${sev.cls}`}>
                  {sev.label}
                </span>
                {app.isProtected && (
                  <span className="inline-flex items-center gap-1 rounded-full border border-zinc-500/25 bg-zinc-500/10 px-2 py-0.5 text-[9px] font-bold text-zinc-500">
                    <Lock className="h-2.5 w-2.5" />
                    Protected
                  </span>
                )}
              </div>
              <div className="mt-1.5 h-1.5 w-full overflow-hidden rounded-full bg-zinc-500/15">
                <div className={`h-full rounded-full ${sev.bar}`} style={{ width: `${barPct}%` }} />
              </div>
              <p className="aegis-text-muted mt-1 truncate text-[10px]">{app.plainImpactLabel}</p>
            </div>
          </div>
        </td>
        <td className="px-3 py-3 text-right tabular-nums">
          <div className="aegis-text-primary font-bold">
            {app.totalRamMb >= 1024
              ? `${(app.totalRamMb / 1024).toFixed(2)} GB`
              : `${Math.round(app.totalRamMb)} MB`}
          </div>
          <div className="aegis-text-muted text-[10px]">{app.ramSharePercent.toFixed(1)}% RAM</div>
        </td>
        <td className="aegis-text-primary px-3 py-3 text-right font-semibold tabular-nums">
          {app.totalCpuPercent.toFixed(1)}%
        </td>
        <td className="aegis-text-secondary px-3 py-3 text-right tabular-nums">
          {netMbps >= 0.05 ? `${netMbps.toFixed(1)} Mbps` : "—"}
        </td>
        <td className="aegis-text-secondary px-3 py-3 text-right tabular-nums">
          {app.diskIoBps > 0 ? formatDiskRate(app.diskIoBps) : "—"}
        </td>
        <td className="px-4 py-3">
          <div className="flex items-center justify-end gap-1.5">
            {primaryChild && (
              <button
                type="button"
                onClick={() => onOpenLocation(primaryChild.pid)}
                title="Open File Location"
                className="aegis-subtle-surface aegis-text-secondary inline-flex h-7 w-7 items-center justify-center rounded-full transition hover:opacity-80"
              >
                <FolderOpen className="h-3.5 w-3.5" />
              </button>
            )}
            {app.isSelfRuntime && (
              <span
                title={protectedRuntimeLabel}
                className="aegis-text-muted inline-flex h-7 items-center rounded-full px-2 text-[10px] font-semibold"
              >
                {protectedRuntimeLabel}
              </span>
            )}
            {primaryChild &&
              !app.isSelfRuntime &&
              (!app.isProtected || app.processName.toLowerCase() === "explorer.exe") &&
              app.processName.toLowerCase() !== "aegis-pc.exe" && (
                <button
                  type="button"
                  onClick={() => onRestartProcess(primaryChild.pid, app.processName)}
                  title={
                    app.processName.toLowerCase() === "explorer.exe"
                      ? "Restart Windows Explorer"
                      : `Restart ${app.friendlyName}`
                  }
                  className="aegis-subtle-surface aegis-text-primary inline-flex h-7 items-center gap-1 rounded-full px-2.5 text-[10px] font-semibold transition hover:bg-sky-500/20 hover:text-sky-500"
                >
                  <RotateCw className="h-3 w-3" />
                  Restart
                </button>
              )}
            {!app.isProtected && !app.isSelfRuntime && (
              <button
                type="button"
                onClick={() => onConfirmKillGroup(app)}
                title={`End Task: ${app.friendlyName}`}
                className="inline-flex h-7 items-center gap-1 rounded-full border border-rose-500/25 bg-rose-500/10 px-2.5 text-[10px] font-semibold text-rose-500 transition hover:bg-rose-600 hover:text-white"
              >
                <OctagonX className="h-3 w-3" />
                End
              </button>
            )}
          </div>
        </td>
      </tr>
      {isExpanded &&
        app.children.map((child) => (
          <tr key={`child-${child.pid}`} className="bg-zinc-500/[0.04] text-[11px]">
            <td className="py-2 pl-11 pr-4">
              <span className="aegis-text-secondary font-mono">
                {child.name} #{child.pid}
              </span>
              <span className="aegis-text-muted ml-2">{child.status}</span>
            </td>
            <td className="aegis-text-secondary px-3 py-2 text-right tabular-nums">
              {child.memoryMb >= 1024
                ? `${(child.memoryMb / 1024).toFixed(2)} GB`
                : `${child.memoryMb.toFixed(0)} MB`}
            </td>
            <td className="aegis-text-secondary px-3 py-2 text-right tabular-nums">
              {child.cpuPercent.toFixed(1)}%
            </td>
            <td className="aegis-text-muted px-3 py-2 text-right tabular-nums">
              {child.activeConnections > 0 ? `${child.activeConnections} ${connShort}` : "—"}
            </td>
            <td className="aegis-text-muted px-3 py-2 text-right tabular-nums">
              {child.diskReadKbps + child.diskWriteKbps > 0
                ? formatDiskRate((child.diskReadKbps + child.diskWriteKbps) * 1024)
                : "—"}
            </td>
            <td className="px-4 py-2 text-right">
              <button
                type="button"
                disabled={child.isProtected || child.isSelfRuntime}
                onClick={() => onConfirmKill(child)}
                title={
                  child.isSelfRuntime
                    ? protectedRuntimeLabel
                    : child.isProtected
                      ? "Protected Windows system process cannot be terminated"
                      : "End this PID"
                }
                className="inline-flex h-6 w-6 items-center justify-center rounded-full border border-rose-500/25 bg-rose-500/10 text-rose-500 transition hover:bg-rose-500 hover:text-white disabled:cursor-not-allowed disabled:opacity-30"
              >
                <OctagonX className="h-3 w-3" />
              </button>
            </td>
          </tr>
        ))}
    </Fragment>
  );
});
