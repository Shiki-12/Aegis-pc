import { Cpu, Gauge, HardDrive, MonitorCog, Sparkles } from "lucide-react";
import { formatMessage } from "../../i18n/format";
import { useI18n } from "../../i18n/I18nContext";
import { isWindowsPlatform } from "../../services/platform";
import type {
  DiagnosticTriggerContext,
  PerformanceSnapshot,
  PlatformInfo,
} from "../../types/agent";
import { formatUptime } from "./formatters";

interface PerformanceSubTabProps {
  data: PerformanceSnapshot | null;
  platform: PlatformInfo;
  onAnalyzeWithAI: (ctx: DiagnosticTriggerContext) => void;
}

export function PerformanceSubTab({ data, platform, onAnalyzeWithAI }: PerformanceSubTabProps) {
  const { t } = useI18n();
  const windowsPlatform = isWindowsPlatform(platform);

  if (!data) {
    return (
      <div className="aegis-card flex min-h-[280px] items-center justify-center rounded-[24px] p-8 text-xs aegis-text-muted">
        {t.details.loadingTelemetry}
      </div>
    );
  }

  return (
    <div className="flex flex-col gap-4">
      <div className="grid grid-cols-1 gap-4 lg:grid-cols-12">
        {/* CPU Detail */}
        <section className="aegis-card flex flex-col gap-3 rounded-[24px] p-5 lg:col-span-7">
          <div className="flex flex-wrap items-start justify-between gap-2">
            <div className="min-w-0">
              <div className="flex items-center gap-2">
                <Cpu className="aegis-text-primary h-4 w-4 shrink-0" />
                <h3 className="aegis-text-primary text-sm font-semibold">{t.details.cpuTitle}</h3>
              </div>
              <p className="aegis-text-muted mt-0.5 truncate text-xs">{data.cpuBrand}</p>
            </div>
            <span className="aegis-text-primary text-2xl font-light tracking-tight tabular-nums">
              {data.cpuTotalPercent.toFixed(1)}%
            </span>
          </div>

          <div className="grid grid-cols-2 gap-2.5 sm:grid-cols-4">
            <div className="aegis-subtle-surface rounded-2xl px-3 py-2">
              <p className="aegis-text-muted text-[10px]">{t.details.coresThreads}</p>
              <p className="aegis-text-primary text-xs font-bold tabular-nums">
                {data.physicalCores}C / {data.logicalCores}T
              </p>
            </div>
            <div className="aegis-subtle-surface rounded-2xl px-3 py-2">
              <p className="aegis-text-muted text-[10px]">{t.details.clockSpeed}</p>
              <p className="aegis-text-primary text-xs font-bold tabular-nums">
                {(data.cpuFrequencyMhz / 1000).toFixed(2)} GHz
              </p>
            </div>
            <div className="aegis-subtle-surface rounded-2xl px-3 py-2">
              <p className="aegis-text-muted text-[10px]">{t.details.totalProcesses}</p>
              <p className="aegis-text-primary text-xs font-bold tabular-nums">
                {data.processCount}
              </p>
            </div>
            <div className="aegis-subtle-surface rounded-2xl px-3 py-2">
              <p className="aegis-text-muted text-[10px]">{t.details.uptime}</p>
              <p className="aegis-text-primary truncate text-xs font-bold tabular-nums">
                {formatUptime(data.uptimeSeconds)}
              </p>
            </div>
          </div>

          <div>
            <p className="aegis-text-muted mb-1.5 text-[11px] font-medium">
              {formatMessage(t.details.loadPerCore, { threads: data.cpuPerCore.length })}
            </p>
            <div className="grid grid-cols-4 gap-2 sm:grid-cols-8">
              {data.cpuPerCore.map((val, idx) => (
                <div key={idx} className="aegis-subtle-surface rounded-xl px-2 py-1.5">
                  <div className="flex items-center justify-between text-[10px] tabular-nums">
                    <span className="aegis-text-muted">C{idx}</span>
                    <span className="aegis-text-primary font-semibold">{Math.round(val)}%</span>
                  </div>
                  <div className="mt-1 h-1.5 overflow-hidden rounded-full bg-zinc-500/15">
                    <div
                      className="h-full rounded-full bg-[#141416] transition-all duration-300 dark:bg-zinc-200"
                      style={{
                        width: `${Math.min(100, Math.max(4, val))}%`,
                        backgroundColor: "var(--chart-stroke)",
                      }}
                    />
                  </div>
                </div>
              ))}
            </div>
          </div>
        </section>

        {/* RAM & Commit Charge Detail */}
        <section className="aegis-obsidian flex flex-col justify-between gap-3 rounded-[24px] p-5 lg:col-span-5">
          <div className="flex items-start justify-between gap-2">
            <div>
              <div className="flex items-center gap-2">
                <Gauge className="h-4 w-4 text-zinc-300" />
                <h3 className="text-sm font-semibold text-white">{t.details.memoryTitle}</h3>
              </div>
              <p className="mt-0.5 text-xs text-zinc-400">
                {windowsPlatform
                  ? t.details.memorySourceWindows
                  : t.details.memorySourceLinux}
              </p>
            </div>
            <span className="text-3xl font-light tracking-tight text-white tabular-nums">
              {data.ramPercent}%
            </span>
          </div>

          <div className="h-2.5 overflow-hidden rounded-full bg-white/12">
            <div
              className="h-full rounded-full bg-white transition-all duration-300"
              style={{ width: `${Math.min(100, data.ramPercent)}%` }}
            />
          </div>

          <div className="grid grid-cols-2 gap-2.5">
            <div className="rounded-2xl bg-white/8 px-3 py-2.5">
              <p className="text-[10px] text-zinc-400">{t.details.memoryUsedTotal}</p>
              <p className="mt-0.5 text-sm font-semibold text-white tabular-nums">
                {data.ramUsedGb} / {data.ramTotalGb} GB
              </p>
            </div>
            <div className="rounded-2xl bg-white/8 px-3 py-2.5">
              <p className="text-[10px] text-zinc-400">{t.details.memoryAvailable}</p>
              <p className="mt-0.5 text-sm font-semibold text-emerald-300 tabular-nums">
                {data.ramAvailableGb} GB
              </p>
            </div>
            <div className="rounded-2xl bg-white/8 px-3 py-2.5">
              <p className="text-[10px] text-zinc-400">{t.details.commitCharge}</p>
              <p className="mt-0.5 text-xs font-semibold text-zinc-200 tabular-nums">
                {data.commitUsedGb} / {data.commitTotalGb} GB
              </p>
            </div>
            <button
              type="button"
              onClick={() =>
                onAnalyzeWithAI({
                  sourceTab: "performance",
                  title: `Performance Evaluation (CPU ${Math.round(data.cpuTotalPercent)}%, RAM ${data.ramPercent}%)`,
                  summary: `RAM used ${data.ramUsedGb}/${data.ramTotalGb} GB (${data.ramPercent}%), CPU ${data.cpuTotalPercent.toFixed(1)}%, Disk I/O Read ${data.diskReadMbS} MB/s.`,
                })
              }
              className="flex items-center justify-center gap-1.5 rounded-2xl bg-white px-3 py-2 text-xs font-semibold text-[#141416] transition hover:bg-zinc-200"
            >
              <Sparkles className="h-3.5 w-3.5" />
              {t.details.analyzeWithAi}
            </button>
          </div>
        </section>
      </div>

      {/* Storage Drives & Live I/O + GPU */}
      <div className="grid grid-cols-1 gap-4 lg:grid-cols-12">
        <section className="aegis-card flex flex-col gap-3 rounded-[24px] p-5 lg:col-span-6">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <HardDrive className="aegis-text-primary h-4 w-4" />
              <h3 className="aegis-text-primary text-sm font-semibold">
                {t.details.storageIoTitle}
              </h3>
            </div>
            <div className="flex items-center gap-3 text-[11px] tabular-nums">
              <span className="aegis-text-secondary">
                {t.details.readLabel}{" "}
                <strong className="aegis-text-primary">{data.diskReadMbS} MB/s</strong>
              </span>
              <span className="aegis-text-secondary">
                {t.details.writeLabel}{" "}
                <strong className="aegis-text-primary">{data.diskWriteMbS} MB/s</strong>
              </span>
            </div>
          </div>

          <div className="space-y-2.5">
            {data.disks.map((disk) => (
              <div
                key={disk.mountPoint}
                className="aegis-subtle-surface rounded-2xl px-3.5 py-2.5"
              >
                <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
                  <div className="flex items-center gap-2">
                    <span className="aegis-text-primary font-bold">{disk.mountPoint}</span>
                    <span className="aegis-text-secondary">{disk.name}</span>
                    <span className="rounded-full bg-zinc-500/12 px-2 py-0.5 text-[10px] font-semibold aegis-text-muted">
                      {disk.kind} · {disk.fileSystem || t.details.noFileSystem}
                    </span>
                  </div>
                  <span className="aegis-text-primary font-semibold tabular-nums">
                    {formatMessage(t.details.diskFreeOf, {
                      free: disk.freeGb,
                      total: disk.totalGb,
                      percent: disk.usedPercent,
                    })}
                  </span>
                </div>
                <div className="mt-2 h-1.5 overflow-hidden rounded-full bg-zinc-500/15">
                  <div
                    className="h-full rounded-full transition-all duration-300"
                    style={{
                      width: `${disk.usedPercent}%`,
                      backgroundColor:
                        disk.usedPercent >= 90 ? "#e11d48" : "var(--chart-stroke)",
                    }}
                  />
                </div>
              </div>
            ))}
          </div>
        </section>

        <section className="aegis-card flex flex-col gap-3 rounded-[24px] p-5 lg:col-span-6">
          <div className="flex items-center gap-2">
            <MonitorCog className="aegis-text-primary h-4 w-4" />
            <h3 className="aegis-text-primary text-sm font-semibold">{t.details.gpuTitle}</h3>
          </div>

          {data.gpus.length === 0 ? (
            <p className="aegis-text-muted py-6 text-center text-xs">
              {t.details.gpuNotFound}
            </p>
          ) : (
            <div className="space-y-2.5">
              {data.gpus.map((gpu, idx) => (
                <div
                  key={`${gpu.name}-${idx}`}
                  className="aegis-subtle-surface space-y-2 rounded-2xl p-3.5"
                >
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div>
                      <p className="aegis-text-primary text-xs font-bold">{gpu.name}</p>
                      <p className="aegis-text-muted text-[10px]">
                        {gpu.vendor} · {formatMessage(t.details.gpuSource, { source: gpu.source })}
                        {gpu.driverVersion
                          ? ` · ${formatMessage(t.details.gpuDriver, { version: gpu.driverVersion })}`
                          : ""}
                      </p>
                    </div>
                    {gpu.utilizationPercent !== null && (
                      <span className="aegis-text-primary text-lg font-light tabular-nums">
                        {gpu.utilizationPercent.toFixed(0)}%
                      </span>
                    )}
                  </div>

                  <div className="flex flex-wrap gap-3 text-[11px] tabular-nums">
                    {gpu.vramTotalMb !== null && (
                      <span className="aegis-text-secondary">
                        {t.details.vram}:{" "}
                        <strong className="aegis-text-primary">
                          {gpu.vramUsedMb !== null ? `${gpu.vramUsedMb} / ` : ""}
                          {gpu.vramTotalMb} MB
                        </strong>
                      </span>
                    )}
                    {gpu.temperatureC !== null && (
                      <span className="aegis-text-secondary">
                        {t.details.temp}:{" "}
                        <strong className="aegis-text-primary">{gpu.temperatureC}°C</strong>
                      </span>
                    )}
                    {gpu.powerWatts !== null && (
                      <span className="aegis-text-secondary">
                        {t.details.power}:{" "}
                        <strong className="aegis-text-primary">{gpu.powerWatts} W</strong>
                      </span>
                    )}
                    {gpu.fanPercent !== null && (
                      <span className="aegis-text-secondary">
                        {t.details.fan}:{" "}
                        <strong className="aegis-text-primary">{gpu.fanPercent}%</strong>
                      </span>
                    )}
                  </div>
                </div>
              ))}
            </div>
          )}
        </section>
      </div>
    </div>
  );
}
