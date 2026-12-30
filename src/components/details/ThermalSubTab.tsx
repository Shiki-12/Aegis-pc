import {
  BatteryCharging,
  Cpu,
  HardDrive,
  Info,
  Monitor,
  ShieldAlert,
  Sparkles,
  Thermometer,
} from "lucide-react";
import { formatMessage } from "../../i18n/format";
import { useI18n } from "../../i18n/I18nContext";
import { isLinuxPlatform, supportsUacElevation } from "../../services/platform";
import type { DiagnosticTriggerContext, PlatformInfo, ThermalSnapshot } from "../../types/agent";

interface ThermalSubTabProps {
  data: ThermalSnapshot | null;
  platform: PlatformInfo;
  onRestartAsAdmin?: () => void;
  onAnalyzeWithAI: (ctx: DiagnosticTriggerContext) => void;
}

export function ThermalSubTab({
  data,
  platform,
  onRestartAsAdmin,
  onAnalyzeWithAI,
}: ThermalSubTabProps) {
  const { t } = useI18n();
  const canElevate = supportsUacElevation(platform) && Boolean(onRestartAsAdmin);
  if (!data) {
    return (
      <div className="aegis-card flex min-h-[280px] items-center justify-center rounded-[24px] p-8 text-xs aegis-text-muted">
        {t.common.loading}
      </div>
    );
  }

  const effectiveSystemTemp = data.cpuTempC ?? data.systemTempC ?? null;
  const systemCardTitle =
    data.cpuTempC !== null ? t.details.tempCpu : t.details.tempSystemCpu;
  const systemCardSub =
    data.cpuTempC !== null
      ? t.platform.thermalDirectSensor
      : data.systemTempC != null
        ? `${t.platform.thermalAcpiZone} (${data.primaryZoneLabel ?? "TZ0"})`
        : "N/A";

  const hasGpuTemp = data.gpuTempC !== null;
  const gpuPrimaryValue = hasGpuTemp
    ? `${data.gpuTempC!.toFixed(1)}°C`
    : data.gpuUtilizationPercent != null
      ? `${data.gpuUtilizationPercent.toFixed(0)}%`
      : t.details.standby;
  const gpuSubtext = hasGpuTemp
    ? (data.gpuName ?? t.details.gpuSensor)
    : data.gpuName
      ? formatMessage(t.details.gpuNoSensor, { name: data.gpuName })
      : t.details.gpuNoSensorPlain;

  const statusBadgeClass = (status: string) => {
    switch (status) {
      case "HOT":
        return "bg-rose-500/15 text-rose-500 border-rose-500/30";
      case "WARM":
        return "bg-amber-500/15 text-amber-600 border-amber-500/30";
      case "COOL":
        return "bg-sky-500/15 text-sky-600 border-sky-500/25";
      default:
        return "bg-emerald-500/12 text-emerald-600 border-emerald-500/25";
    }
  };

  const formatTempShort = (val: number | null | undefined) =>
    val != null ? `${val.toFixed(1)}°C` : "N/A";

  const statusLabel = (status: string) => {
    switch (status) {
      case "HOT":
        return t.details.thermalStatusHot;
      case "WARM":
        return t.details.thermalStatusWarm;
      case "COOL":
        return t.details.thermalStatusCool;
      default:
        return t.details.thermalStatusNormal;
    }
  };

  const isWarmInsight =
    (effectiveSystemTemp ?? 0) >= 68 || (data.diskTempC ?? 0) >= 55;

  return (
    <div className="flex flex-col gap-4">
      {/* Summary Cards */}
      <div className="grid grid-cols-1 gap-3.5 sm:grid-cols-2 xl:grid-cols-4">
        <div className="aegis-obsidian rounded-[22px] p-4">
          <div className="flex items-center justify-between text-xs text-zinc-400">
            <span className="inline-flex items-center gap-1.5">
              <Cpu className="h-3.5 w-3.5" />
              {systemCardTitle}
            </span>
            <Thermometer className="h-3.5 w-3.5" />
          </div>
          <p className="mt-2 text-2xl font-light text-white tabular-nums">
            {effectiveSystemTemp !== null ? `${effectiveSystemTemp.toFixed(1)}°C` : "N/A"}
          </p>
          <p className="mt-1 truncate text-[10.5px] text-zinc-400">{systemCardSub}</p>
        </div>

        <div className="aegis-card rounded-[22px] p-4">
          <div className="aegis-text-muted flex items-center justify-between text-xs">
            <span className="inline-flex items-center gap-1.5">
              <Monitor className="h-3.5 w-3.5" />
              {hasGpuTemp ? t.details.tempGpu : t.details.gpuLabel}
            </span>
            {hasGpuTemp && <Thermometer className="h-3.5 w-3.5" />}
          </div>
          <p className="aegis-text-primary mt-2 text-2xl font-light tabular-nums">
            {gpuPrimaryValue}
          </p>
          <p className="aegis-text-muted mt-1 truncate text-[10.5px]" title={gpuSubtext}>
            {gpuSubtext}
          </p>
        </div>

        <div className="aegis-card rounded-[22px] p-4">
          <div className="aegis-text-muted flex items-center justify-between text-xs">
            <span className="inline-flex items-center gap-1.5">
              <HardDrive className="h-3.5 w-3.5" />
              {t.details.storageTempTitle}
            </span>
            <Thermometer className="h-3.5 w-3.5" />
          </div>
          <p className="aegis-text-primary mt-2 text-2xl font-light tabular-nums">
            {data.diskTempC !== null ? `${data.diskTempC.toFixed(1)}°C` : "N/A"}
          </p>
          <p className="aegis-text-muted mt-1 truncate text-[10.5px]">
            {data.diskTempC !== null ? t.details.storageTempSource : "N/A"}
          </p>
        </div>

        <div className="aegis-card rounded-[22px] p-4">
          <div className="aegis-text-muted flex items-center justify-between text-xs">
            <span className="inline-flex items-center gap-1.5">
              <BatteryCharging className="h-3.5 w-3.5" />
              {t.details.powerTitle}
            </span>
          </div>
          <p className="aegis-text-primary mt-2 text-lg font-semibold tabular-nums">
            {data.power.hasBattery && data.power.batteryPercent !== null
              ? `${data.power.batteryPercent}% (${data.power.isOnBattery ? t.details.batteryLabel : t.details.acPower})`
              : t.details.acPower}
          </p>
          <p className="aegis-text-muted truncate text-[11px]">{data.power.powerPlanName}</p>
        </div>
      </div>

      {/* Honest Privilege Notice (only when Standard mode & missing sensors) */}
      {data.adminRecommendedReason && (
        <div className="flex flex-wrap items-center justify-between gap-3 rounded-[22px] border border-amber-500/35 bg-amber-500/14 px-5 py-3.5 text-xs">
          <div className="flex items-start gap-2.5 text-amber-700">
            <ShieldAlert className="mt-0.5 h-4 w-4 shrink-0" />
            <span>
              {canElevate
                ? data.adminRecommendedReason
                : t.platform.adminLinuxNote}
            </span>
          </div>
          {canElevate && onRestartAsAdmin && (
            <button
              type="button"
              onClick={onRestartAsAdmin}
              className="shrink-0 rounded-full bg-[#141416] px-4 py-1.5 text-xs font-semibold text-white transition hover:bg-zinc-800"
            >
              {t.settings.adminBtn}
            </button>
          )}
        </div>
      )}

      {/* Aegis Thermal Insight (1 concise plain-language line) */}
      {data.insightMessage && (
        <div
          className={`flex items-start gap-2.5 rounded-[20px] border px-4 py-3 text-xs leading-relaxed ${
            isWarmInsight
              ? "border-amber-500/30 bg-amber-500/10 text-amber-700"
              : "aegis-subtle-surface aegis-text-secondary"
          }`}
        >
          <Thermometer className="mt-0.5 h-4 w-4 shrink-0" />
          <span>
            <strong className="font-semibold">{t.details.thermalInsight}</strong>{" "}
            {data.insightMessage}
          </span>
        </div>
      )}

      {/* Detailed Sensors List */}
      <section className="aegis-card rounded-[24px] p-5">
        <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
          <div>
            <div className="flex items-center gap-1.5">
              <h3 className="aegis-text-primary text-sm font-semibold">
                {formatMessage(t.details.hardwareSensors, { count: data.sensors.length })}
              </h3>
              {data.hardwareBridgeHint && (
                <span
                  title={data.hardwareBridgeHint}
                  aria-label={data.hardwareBridgeHint}
                  className="aegis-text-muted inline-flex cursor-help items-center rounded-full p-0.5 transition hover:opacity-80"
                >
                  <Info className="h-3.5 w-3.5" />
                </span>
              )}
            </div>
            <p className="aegis-text-muted text-[11px]">{t.details.realSensorsNote}</p>
          </div>
          <button
            type="button"
            onClick={() =>
              onAnalyzeWithAI({
                sourceTab: "thermal",
                title: formatMessage(t.details.thermalEvalTitle, {
                  plan: data.power.powerPlanName,
                }),
                summary: formatMessage(t.details.thermalEvalSummary, {
                  plan: data.power.powerPlanName,
                  systemLabel: systemCardTitle,
                  systemTemp: formatTempShort(effectiveSystemTemp),
                  gpuTemp: formatTempShort(data.gpuTempC),
                  diskTemp: formatTempShort(data.diskTempC),
                  count: data.sensors.length,
                }),
              })
            }
            className="inline-flex items-center gap-1.5 rounded-full bg-[#141416] px-3.5 py-1.5 text-xs font-semibold text-white transition hover:bg-zinc-800"
          >
            <Sparkles className="h-3.5 w-3.5" />
            {t.maintenance.analyzeWithAi}
          </button>
        </div>

        {data.sensors.length === 0 ? (
          <div className="py-10 text-center text-xs aegis-text-muted">
            <p>{t.platform.thermalNoSensors}</p>
            {isLinuxPlatform(platform) && (
              <p className="mt-1 text-[11px]">{t.platform.thermalLinuxNote}</p>
            )}
          </div>
        ) : (
          <div className="grid grid-cols-1 gap-2.5 md:grid-cols-2">
            {data.sensors.map((sensor) => {
              const pct =
                sensor.unit === "°C"
                  ? Math.min(100, Math.round((sensor.valueC / sensor.maxSafeC) * 100))
                  : 50;
              return (
                <div
                  key={sensor.id}
                  className="aegis-subtle-surface flex flex-col gap-2 rounded-2xl p-3.5"
                >
                  <div className="flex items-start justify-between gap-2">
                    <div className="min-w-0">
                      <p className="aegis-text-primary truncate text-xs font-semibold">
                        {sensor.label}
                      </p>
                      <p className="aegis-text-muted text-[10px]">
                        {sensor.rawCode ? `${sensor.rawCode} · ` : ""}
                        {sensor.category} · {formatMessage(t.details.sensorSource, { source: sensor.source })}
                      </p>
                    </div>
                    <div className="flex shrink-0 items-center gap-2">
                      <span
                        className={`rounded-full border px-2 py-0.5 text-[9px] font-bold ${statusBadgeClass(sensor.status)}`}
                      >
                        {statusLabel(sensor.status)}
                      </span>
                      <span className="aegis-text-primary text-sm font-bold tabular-nums">
                        {sensor.valueC} {sensor.unit}
                      </span>
                    </div>
                  </div>

                  {sensor.unit === "°C" && (
                    <div className="h-1.5 overflow-hidden rounded-full bg-zinc-500/15">
                      <div
                        className="h-full rounded-full transition-all duration-300"
                        style={{
                          width: `${pct}%`,
                          backgroundColor:
                            sensor.status === "HOT"
                              ? "#e11d48"
                              : sensor.status === "WARM"
                                ? "#d97706"
                                : "var(--chart-stroke)",
                        }}
                      />
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        )}
      </section>
    </div>
  );
}
