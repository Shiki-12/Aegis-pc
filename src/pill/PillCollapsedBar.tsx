import { ShieldCheck } from "lucide-react";
import type { PillMetricSlot } from "../types/agent";

interface PillCollapsedBarProps {
  isDark: boolean;
  slots: PillMetricSlot[];
  clockText: string;
  cpuPercent: number;
  ramPercent: number;
  downloadMbps: number | null;
  tempC: number | null;
  awaitingApproval: boolean;
  onExpand: () => void;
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
  onExpand,
}: PillCollapsedBarProps) {
  const highStress = cpuPercent >= 85 || ramPercent >= 85;
  const dividerCls = isDark ? "bg-white/15" : "bg-black/12";
  const labelCls = isDark ? "text-zinc-400" : "text-zinc-500";
  const pillSurface = isDark ? "aegis-pill-dark" : "aegis-pill-light";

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
        title="Geser Floating Pill"
        className={`flex h-6 w-6 shrink-0 cursor-grab items-center justify-center rounded-full active:cursor-grabbing ${
          isDark ? "bg-white/10 text-white" : "bg-[#141416] text-white"
        }`}
      >
        <ShieldCheck className="pointer-events-none h-3.5 w-3.5" />
      </div>

      {/* Clickable Metrics Region */}
      <button
        type="button"
        onClick={onExpand}
        title="Klik untuk membuka AegisPC HUD"
        className="relative z-20 flex min-w-0 flex-1 items-center justify-center gap-2 rounded-full px-1 py-1 text-left transition hover:opacity-90"
      >
        {slots.map((slot, idx) => (
          <span key={slot} className="inline-flex items-center gap-2">
            {idx > 0 && <span className={`h-3 w-px shrink-0 ${dividerCls}`} />}
            {renderSlot(slot)}
          </span>
        ))}
      </button>

      {awaitingApproval ? (
        <button
          type="button"
          onClick={onExpand}
          className="relative z-20 inline-flex shrink-0 items-center gap-1 rounded-full bg-amber-400/95 px-2 py-0.5 text-[9.5px] font-bold text-zinc-950 transition hover:bg-amber-300"
        >
          <span className="h-1.5 w-1.5 animate-pulse rounded-full bg-zinc-950" />
          Plan
        </button>
      ) : highStress ? (
        <span
          title="Beban CPU atau RAM sedang tinggi (> 85%)"
          className="mr-0.5 h-2 w-2 shrink-0 rounded-full bg-rose-500 shadow-[0_0_8px_rgba(244,63,94,0.8)]"
        />
      ) : null}
    </div>
  );
}
