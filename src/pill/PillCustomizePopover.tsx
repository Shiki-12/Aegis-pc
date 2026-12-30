import { Check } from "lucide-react";
import { useI18n } from "../i18n/I18nContext";
import type { PillAnchor, PillConfig, PillMetricSlot } from "../types/agent";

interface PillCustomizePopoverProps {
  config: PillConfig;
  isDark: boolean;
  onChange: (next: PillConfig) => void;
}

export function PillCustomizePopover({
  config,
  isDark,
  onChange,
}: PillCustomizePopoverProps) {
  const { t } = useI18n();

  const slotOptions: Array<{ id: PillMetricSlot; label: string }> = [
    { id: "clock", label: t.settings.slotClock },
    { id: "cpu", label: t.settings.slotCpu },
    { id: "ram", label: t.settings.slotRam },
    { id: "network", label: t.settings.slotNetwork },
    { id: "thermal", label: t.settings.slotThermal },
  ];

  const anchorOptions: Array<{ id: PillAnchor; label: string }> = [
    { id: "top-center", label: t.settings.anchorTopCenter },
    { id: "top-right", label: t.settings.anchorTopRight },
    { id: "bottom-right", label: t.settings.anchorBottomRight },
    { id: "free", label: t.settings.anchorFree },
  ];

  const toggleSlot = (slot: PillMetricSlot) => {
    const exists = config.slots.includes(slot);
    let nextSlots: PillMetricSlot[];
    if (exists) {
      if (config.slots.length <= 1) return;
      nextSlots = config.slots.filter((s) => s !== slot);
    } else {
      if (config.slots.length >= 4) return;
      nextSlots = [...config.slots, slot];
    }
    onChange({ ...config, slots: nextSlots });
  };

  const surfaceCls = isDark
    ? "bg-white/[0.06] border border-white/[0.1]"
    : "bg-black/[0.04] border border-black/[0.07]";
  const mutedCls = isDark ? "text-zinc-400" : "text-zinc-500";
  const activeBtn = isDark ? "bg-white text-[#141416]" : "bg-[#141416] text-white";
  const idleBtn = isDark
    ? "bg-white/[0.07] text-zinc-300 hover:bg-white/[0.12]"
    : "bg-black/[0.05] text-zinc-700 hover:bg-black/[0.09]";

  return (
    <div className="flex flex-col gap-3">
      <div className={`rounded-2xl p-2.5 ${surfaceCls}`}>
        <div className="mb-1.5 flex items-center justify-between text-[10px]">
          <span className={`font-semibold uppercase tracking-wider ${mutedCls}`}>
            {t.settings.pillSlots}
          </span>
          <span className={`tabular-nums ${mutedCls}`}>{config.slots.length}/4</span>
        </div>
        <div className="flex flex-wrap gap-1.5">
          {slotOptions.map((opt) => {
            const active = config.slots.includes(opt.id);
            const disabled = !active && config.slots.length >= 4;
            return (
              <button
                key={opt.id}
                type="button"
                disabled={disabled}
                onClick={() => toggleSlot(opt.id)}
                className={`inline-flex items-center gap-1 rounded-full px-2.5 py-1 text-[10.5px] font-semibold transition disabled:opacity-40 ${
                  active ? activeBtn : idleBtn
                }`}
              >
                {active && <Check className="h-3 w-3" />}
                {opt.label}
              </button>
            );
          })}
        </div>
      </div>

      <div className={`rounded-2xl p-2.5 ${surfaceCls}`}>
        <p className={`mb-1.5 text-[10px] font-semibold uppercase tracking-wider ${mutedCls}`}>
          {t.settings.pillAnchor}
        </p>
        <div className="grid grid-cols-2 gap-1.5">
          {anchorOptions.map((opt) => {
            const active = config.anchor === opt.id;
            return (
              <button
                key={opt.id}
                type="button"
                onClick={() => onChange({ ...config, anchor: opt.id })}
                className={`rounded-xl py-1.5 text-[10.5px] font-semibold transition ${
                  active ? activeBtn : idleBtn
                }`}
              >
                {opt.label}
              </button>
            );
          })}
        </div>
      </div>

      <div className={`flex items-center justify-between rounded-2xl px-3 py-2 ${surfaceCls}`}>
        <div>
          <p className="text-[11px] font-semibold">{t.settings.pillAutoCollapse}</p>
          <p className={`text-[9.5px] ${mutedCls}`}>{t.settings.pillAutoCollapseSub}</p>
        </div>
        <button
          type="button"
          role="switch"
          aria-checked={config.autoCollapse}
          onClick={() => onChange({ ...config, autoCollapse: !config.autoCollapse })}
          className={`relative h-5 w-9 shrink-0 rounded-full transition-colors ${
            config.autoCollapse
              ? isDark
                ? "bg-emerald-500"
                : "bg-[#141416]"
              : "bg-zinc-500/40"
          }`}
        >
          <span
            className={`absolute top-0.5 h-4 w-4 rounded-full bg-white shadow transition-transform ${
              config.autoCollapse ? "left-4.5" : "left-0.5"
            }`}
          />
        </button>
      </div>

      <div className={`flex items-center justify-between rounded-2xl px-3 py-2 ${surfaceCls}`}>
        <div>
          <p className="text-[11px] font-semibold">{t.settings.pillAutoHideFs}</p>
          <p className={`text-[9.5px] ${mutedCls}`}>{t.settings.pillAutoHideFsSub}</p>
        </div>
        <button
          type="button"
          role="switch"
          aria-checked={config.autoHideFullscreen}
          onClick={() =>
            onChange({ ...config, autoHideFullscreen: !config.autoHideFullscreen })
          }
          className={`relative h-5 w-9 shrink-0 rounded-full transition-colors ${
            config.autoHideFullscreen
              ? isDark
                ? "bg-emerald-500"
                : "bg-[#141416]"
              : "bg-zinc-500/40"
          }`}
        >
          <span
            className={`absolute top-0.5 h-4 w-4 rounded-full bg-white shadow transition-transform ${
              config.autoHideFullscreen ? "left-4.5" : "left-0.5"
            }`}
          />
        </button>
      </div>
    </div>
  );
}
