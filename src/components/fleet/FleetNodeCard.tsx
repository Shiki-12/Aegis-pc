import { ArrowDown, Cpu, Gamepad2, Gauge, Thermometer, Wifi } from "lucide-react";
import { useI18n } from "../../i18n/I18nContext";
import type { FleetNodeSnapshot } from "../../types/agent";

interface FleetNodeCardProps {
  node: FleetNodeSnapshot;
  onSelect: (node: FleetNodeSnapshot) => void;
}

export function FleetNodeCard({ node, onSelect }: FleetNodeCardProps) {
  const { t } = useI18n();
  const isOffline = node.status !== "ONLINE";
  const topFlag = node.flags[0];
  const hasGame = node.flags.some((f) => f.kind === "GAME");
  const hasSusp = node.flags.some((f) => f.kind === "SUSPICIOUS" || f.kind === "CUSTOM");
  const isHighLoad = !isOffline && (node.ramPercent >= 85 || node.cpuPercent >= 85);

  const statusDotCls = isOffline
    ? "bg-zinc-400"
    : hasGame || hasSusp
      ? "bg-rose-500"
      : isHighLoad || node.flags.length > 0
        ? "bg-amber-500"
        : "bg-emerald-500";

  const barTone = (pct: number) =>
    pct >= 85 ? "bg-rose-500" : pct >= 68 ? "bg-amber-500" : "bg-emerald-500";

  const shortSpec = [
    node.hardware.cpuModel.replace(/\(R\)|\(TM\)|Processor|CPU/gi, "").trim().split(" ").slice(0, 3).join(" "),
    `${Math.round(node.hardware.ramTotalGb)} GB`,
    node.hardware.gpuName.split(" ").slice(0, 3).join(" "),
  ]
    .filter(Boolean)
    .join(" • ");

  const topApp = node.topHeavyApps[0];

  return (
    <button
      type="button"
      onClick={() => onSelect(node)}
      className={`aegis-card group flex flex-col gap-3 rounded-[22px] p-4 text-left transition-all duration-200 hover:-translate-y-0.5 ${
        isOffline ? "opacity-65" : ""
      } ${hasGame || hasSusp ? "ring-1 ring-rose-500/35" : ""}`}
    >
      {/* Top Row: Status + PC Name + Flag Chip */}
      <div className="flex items-start justify-between gap-2">
        <div className="min-w-0">
          <div className="flex items-center gap-2">
            <span className={`h-2 w-2 shrink-0 rounded-full ${statusDotCls}`} />
            <h3 className="aegis-text-primary truncate text-sm font-bold tracking-tight">
              {node.displayName}
            </h3>
          </div>
          <p className="aegis-text-muted mt-0.5 truncate pl-4 font-mono text-[10px]">
            {node.ipAddress}
            {node.isPreview ? ` • ${t.fleet.previewBadge}` : ""}
          </p>
        </div>

        {topFlag && !isOffline && (
          <span
            className={`inline-flex max-w-[130px] shrink-0 items-center gap-1 truncate rounded-full border px-2 py-0.5 text-[10px] font-bold ${
              topFlag.kind === "GAME" || topFlag.kind === "SUSPICIOUS"
                ? "border-rose-500/30 bg-rose-500/14 text-rose-500"
                : "border-amber-500/30 bg-amber-500/14 text-amber-600"
            }`}
          >
            {topFlag.kind === "GAME" && <Gamepad2 className="h-3 w-3 shrink-0" />}
            {topFlag.kind === "BANDWIDTH_HOG" && <Wifi className="h-3 w-3 shrink-0" />}
            <span className="truncate">{topFlag.appName}</span>
          </span>
        )}
      </div>

      {/* Hardware Mini Spec */}
      <p className="aegis-text-muted truncate text-[10.5px] font-medium" title={shortSpec}>
        {shortSpec}
      </p>

      {/* Metrics Grid */}
      <div className="grid grid-cols-2 gap-2">
        <div className="aegis-subtle-surface rounded-xl px-2.5 py-2">
          <div className="aegis-text-muted flex items-center justify-between text-[10px]">
            <span className="inline-flex items-center gap-1">
              <Cpu className="h-3 w-3" />
              {t.fleet.cpuLabel}
            </span>
            <span className="aegis-text-primary font-bold tabular-nums">
              {isOffline ? "—" : `${node.cpuPercent}%`}
            </span>
          </div>
          <div className="mt-1.5 h-1 w-full overflow-hidden rounded-full bg-zinc-500/15">
            <div
              className={`h-full rounded-full ${isOffline ? "bg-zinc-400" : barTone(node.cpuPercent)}`}
              style={{ width: `${isOffline ? 0 : Math.max(4, node.cpuPercent)}%` }}
            />
          </div>
        </div>

        <div className="aegis-subtle-surface rounded-xl px-2.5 py-2">
          <div className="aegis-text-muted flex items-center justify-between text-[10px]">
            <span className="inline-flex items-center gap-1">
              <Gauge className="h-3 w-3" />
              {t.fleet.ramLabel}
            </span>
            <span className="aegis-text-primary font-bold tabular-nums">
              {isOffline ? "—" : `${node.ramPercent}%`}
            </span>
          </div>
          <div className="mt-1.5 h-1 w-full overflow-hidden rounded-full bg-zinc-500/15">
            <div
              className={`h-full rounded-full ${isOffline ? "bg-zinc-400" : barTone(node.ramPercent)}`}
              style={{ width: `${isOffline ? 0 : Math.max(4, node.ramPercent)}%` }}
            />
          </div>
        </div>

        <div className="aegis-subtle-surface flex items-center justify-between rounded-xl px-2.5 py-1.5 text-[10.5px]">
          <span className="aegis-text-muted inline-flex items-center gap-1">
            <ArrowDown className="h-3 w-3 text-emerald-500" />
            {t.fleet.netLabel}
          </span>
          <span className="aegis-text-primary font-semibold tabular-nums">
            {isOffline ? "—" : `${node.downloadMbps.toFixed(1)} Mbps`}
          </span>
        </div>

        <div className="aegis-subtle-surface flex items-center justify-between rounded-xl px-2.5 py-1.5 text-[10.5px]">
          <span className="aegis-text-muted inline-flex items-center gap-1">
            <Thermometer className="h-3 w-3" />
            {t.fleet.tempLabel}
          </span>
          <span className="aegis-text-primary font-semibold tabular-nums">
            {node.highestTempC != null && !isOffline ? `${Math.round(node.highestTempC)}°C` : "—"}
          </span>
        </div>
      </div>

      {/* Footer: Top App */}
      <div className="border-t border-zinc-500/12 pt-2 flex items-center justify-between gap-2 text-[10.5px]">
        <span className="aegis-text-muted truncate">
          {isOffline
            ? `${t.fleet.filterOffline} • ${node.lastSeenAt}`
            : topApp
              ? `${t.fleet.topLabel} ${topApp.friendlyName} • ${
                  topApp.totalRamMb >= 1024
                    ? `${(topApp.totalRamMb / 1024).toFixed(1)} GB`
                    : `${Math.round(topApp.totalRamMb)} MB`
                }`
              : node.status}
        </span>
        <span className="aegis-text-secondary shrink-0 font-semibold opacity-0 transition group-hover:opacity-100">
          {t.fleet.clickToManage}
        </span>
      </div>
    </button>
  );
}
