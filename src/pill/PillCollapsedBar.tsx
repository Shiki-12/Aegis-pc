import { Bell, Server } from "lucide-react";
import { AegisLogo } from "../components/AegisLogo";
import { useI18n } from "../i18n/I18nContext";
import type { FleetAdminNotice, FleetRole, PillMetricSlot } from "../types/agent";

interface PillCollapsedBarProps {
  isDark: boolean;
  slots: PillMetricSlot[];
  clockText: string;
  cpuPercent: number;
  ramPercent: number;
  downloadMbps: number | null;
  tempC: number | null;
  awaitingApproval: boolean;
  fleetRole: FleetRole;
  fleetOnlineCount: number;
  fleetTotalCount: number;
  fleetFlaggedCount: number;
  liveNotice: FleetAdminNotice | null;
  onExpand: () => void;
  onOpenFleetAlert: () => void;
}

export function PillCollapsedBar({
  isDark,
  slots,
  clockText,
  cpuPercent,
  ramPercent,
  downloadMbps,
  tempC,
  awaitingApproval,
  fleetRole,
  fleetOnlineCount,
  fleetTotalCount,
  fleetFlaggedCount,
  liveNotice,
  onExpand,
  onOpenFleetAlert,
}: PillCollapsedBarProps) {
  const { t } = useI18n();
  const highStress = cpuPercent >= 85 || ramPercent >= 85;
  const dividerCls = isDark ? "bg-white/15" : "bg-black/12";
  const labelCls = isDark ? "text-zinc-400" : "text-zinc-500";
  const pillSurface = isDark ? "aegis-pill-dark" : "aegis-pill-light";

  // Dynamic Island takeover when an Admin sends a notice/action to this Client PC
  if (liveNotice) {
    return (
      <div
        className={`${pillSurface} aegis-pill-spring flex h-[38px] w-full items-center gap-2 rounded-full border border-amber-400/50 px-2.5 select-none`}
      >
        <div
          data-tauri-drag-region
          className="flex h-6 w-6 shrink-0 cursor-grab items-center justify-center rounded-full bg-amber-400 text-zinc-950"
        >
          <Bell className="pointer-events-none h-3.5 w-3.5 animate-pulse" />
        </div>
        <button
          type="button"
          onClick={onOpenFleetAlert}
          className="relative z-20 flex min-w-0 flex-1 items-center gap-2 text-left"
        >
          <span className="truncate text-[11.5px] font-bold text-amber-400">
            {liveNotice.title}
          </span>
          <span className={`hidden truncate text-[10.5px] sm:inline ${labelCls}`}>
            {liveNotice.message}
          </span>
        </button>
      </div>
    );
  }

  const renderSlot = (slot: PillMetricSlot) => {
    switch (slot) {
      case "clock":
        return (
          <span key="clock" className="text-[12px] font-semibold tracking-tight tabular-nums">
            {clockText}
          </span>
        );
      case "cpu":
        return (
          <span key="cpu" className="inline-flex items-baseline gap-1 whitespace-nowrap">
            <span className={`text-[9.5px] font-semibold uppercase ${labelCls}`}>CPU</span>
            <span className="text-[11.5px] font-semibold tabular-nums">{cpuPercent}%</span>
          </span>
        );
      case "ram":
        return (
          <span key="ram" className="inline-flex items-baseline gap-1 whitespace-nowrap">
            <span className={`text-[9.5px] font-semibold uppercase ${labelCls}`}>RAM</span>
            <span className="text-[11.5px] font-semibold tabular-nums">{ramPercent}%</span>
          </span>
        );
      case "network":
        return (
          <span key="network" className="inline-flex items-baseline gap-0.5 whitespace-nowrap">
            <span className="text-[10px] font-bold text-emerald-400">↓</span>
            <span className="text-[11.5px] font-semibold tabular-nums">
              {downloadMbps !== null ? downloadMbps.toFixed(1) : "0.0"}
            </span>
            <span className={`text-[9px] ${labelCls}`}>Mb</span>
          </span>
        );
      case "thermal":
        return (
          <span key="thermal" className="inline-flex items-baseline gap-0.5 whitespace-nowrap">
            <span className="text-[11.5px] font-semibold tabular-nums">
              {tempC !== null ? `${Math.round(tempC)}°` : "—"}
            </span>
          </span>
        );
    }
  };

  return (
    <div
      className={`${pillSurface} aegis-pill-spring flex h-[38px] w-full items-center gap-1.5 rounded-full px-2.5 select-none`}
    >
      {/* Subtle Drag Grip */}
      <div
        data-tauri-drag-region
        title={t.pill.dragTooltip}
        className="flex h-6 w-6 shrink-0 cursor-grab items-center justify-center rounded-full active:cursor-grabbing"
      >
        <AegisLogo size={24} className="pointer-events-none rounded-full" paddingClassName="p-0.5" />
      </div>

      {/* Clickable Metrics Region */}
      <button
        type="button"
        onClick={onExpand}
        title={t.pill.openHudTooltip}
        className="relative z-20 flex min-w-0 flex-1 items-center justify-center gap-2 rounded-full px-1 py-1 text-left transition hover:opacity-90"
      >
        {slots.map((slot, idx) => (
          <span key={slot} className="inline-flex items-center gap-2">
            {idx > 0 && <span className={`h-3 w-px shrink-0 ${dividerCls}`} />}
            {renderSlot(slot)}
          </span>
        ))}
      </button>

      {fleetRole === "server" && (
        <button
          type="button"
          onClick={onOpenFleetAlert}
          className={`relative z-20 inline-flex shrink-0 items-center gap-1 rounded-full px-2 py-0.5 text-[9.5px] font-bold tabular-nums transition ${
            fleetFlaggedCount > 0
              ? "bg-amber-400/95 text-zinc-950"
              : isDark
                ? "bg-emerald-500/20 text-emerald-400"
                : "bg-emerald-500/15 text-emerald-700"
          }`}
        >
          <Server className="h-2.5 w-2.5" />
          {fleetOnlineCount}/{fleetTotalCount}
        </button>
      )}

      {fleetRole === "client" && (
        <button
          type="button"
          onClick={onOpenFleetAlert}
          className={`relative z-20 inline-flex shrink-0 items-center gap-1 rounded-full px-1.5 py-0.5 text-[9px] font-bold ${
            isDark ? "bg-sky-500/20 text-sky-400" : "bg-sky-500/15 text-sky-700"
          }`}
        >
          <span className="h-1.5 w-1.5 rounded-full bg-emerald-400" />
          {t.pill.fleetLanBadge}
        </button>
      )}

      {awaitingApproval ? (
        <button
          type="button"
          onClick={onExpand}
          className="relative z-20 inline-flex shrink-0 items-center gap-1 rounded-full bg-amber-400/95 px-2 py-0.5 text-[9.5px] font-bold text-zinc-950 transition hover:bg-amber-300"
        >
          <span className="h-1.5 w-1.5 animate-pulse rounded-full bg-zinc-950" />
          {t.pill.planBadge}
        </button>
      ) : highStress && fleetRole === "standalone" ? (
        <span
          title={t.pill.highLoadTooltip}
          className="mr-0.5 h-2 w-2 shrink-0 rounded-full bg-rose-500 shadow-[0_0_8px_rgba(244,63,94,0.8)]"
        />
      ) : null}
    </div>
  );
}
