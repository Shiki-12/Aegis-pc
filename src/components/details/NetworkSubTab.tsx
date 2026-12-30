import { useMemo, useState } from "react";
import { ArrowDown, ArrowUp, Gauge, Globe, Network, Search, ShieldCheck, Sparkles } from "lucide-react";
import { formatMessage } from "../../i18n/format";
import { useI18n } from "../../i18n/I18nContext";
import { supportsUacElevation } from "../../services/platform";
import type { DiagnosticTriggerContext, NetworkSnapshot, PlatformInfo } from "../../types/agent";
import { formatBps, formatBytesTotal } from "./formatters";

interface NetworkSubTabProps {
  data: NetworkSnapshot | null;
  platform: PlatformInfo;
  onRestartAsAdmin?: () => void;
  onAnalyzeWithAI: (ctx: DiagnosticTriggerContext) => void;
}

export function NetworkSubTab({
  data,
  platform,
  onRestartAsAdmin,
  onAnalyzeWithAI,
}: NetworkSubTabProps) {
  const { t } = useI18n();
  const canElevate = Boolean(onRestartAsAdmin) && supportsUacElevation(platform);
  const [query, setQuery] = useState("");
  const [stateFilter, setStateFilter] = useState<"ALL" | "ESTABLISHED" | "LISTEN">("ALL");

  const filteredConnections = useMemo(() => {
    if (!data) return [];
    const q = query.trim().toLowerCase();
    return data.connections
      .filter((c) => (stateFilter === "ALL" ? true : c.state === stateFilter))
      .filter(
        (c) =>
          !q ||
          c.processName.toLowerCase().includes(q) ||
          c.remoteAddr.toLowerCase().includes(q) ||
          c.serviceHint.toLowerCase().includes(q) ||
          String(c.localPort).includes(q) ||
          String(c.remotePort).includes(q),
      );
  }, [data, query, stateFilter]);

  if (!data) {
    return (
      <div className="aegis-card flex min-h-[280px] items-center justify-center rounded-[24px] p-8 text-xs aegis-text-muted">
        {t.platform.scanningNetwork}
      </div>
    );
  }

  return (
    <div className="flex flex-col gap-4">
      <div className="grid grid-cols-1 gap-4 lg:grid-cols-12">
        <section className="aegis-obsidian flex flex-col justify-between gap-3 rounded-[24px] p-5 lg:col-span-5">
          <div className="flex items-start justify-between gap-2">
            <div>
              <p className="text-[11px] font-medium tracking-wider text-zinc-400 uppercase">
                {t.platform.networkTrafficTitle}
              </p>
              <p className="mt-1 text-xs text-zinc-300">
                {formatMessage(t.details.networkConnectionsSummary, {
                  established: data.establishedCount,
                  listening: data.listeningCount,
                })}
              </p>
            </div>
            <button
              type="button"
              onClick={() =>
                onAnalyzeWithAI({
                  sourceTab: "network",
                  title: t.details.networkAiTitle,
                  summary: formatMessage(t.details.networkAiSummary, {
                    download: formatBps(data.totalDownloadBps),
                    upload: formatBps(data.totalUploadBps),
                    established: data.establishedCount,
                    listening: data.listeningCount,
                  }),
                })
              }
              className="inline-flex items-center gap-1.5 rounded-full bg-white px-3 py-1.5 text-xs font-semibold text-[#141416] transition hover:bg-zinc-200"
            >
              <Sparkles className="h-3.5 w-3.5" />
              {t.details.analyzeWithAi}
            </button>
          </div>

          <div className="grid grid-cols-2 gap-2.5">
            <div className="rounded-2xl bg-white/8 p-3">
              <div className="flex items-center gap-1.5 text-[10px] text-zinc-400">
                <ArrowDown className="h-3 w-3 text-emerald-400" />
                {t.details.downloadLabel}
              </div>
              <p className="mt-1 text-lg font-semibold text-white tabular-nums">
                {formatBps(data.totalDownloadBps)}
              </p>
              <p className="text-[10px] text-zinc-400 tabular-nums">
                {formatMessage(t.details.totalLabel, {
                  value: formatBytesTotal(data.totalReceivedBytes),
                })}
              </p>
            </div>
            <div className="rounded-2xl bg-white/8 p-3">
              <div className="flex items-center gap-1.5 text-[10px] text-zinc-400">
                <ArrowUp className="h-3 w-3 text-sky-400" />
                {t.details.uploadLabel}
              </div>
              <p className="mt-1 text-lg font-semibold text-white tabular-nums">
                {formatBps(data.totalUploadBps)}
              </p>
              <p className="text-[10px] text-zinc-400 tabular-nums">
                {formatMessage(t.details.totalLabel, {
                  value: formatBytesTotal(data.totalTransmittedBytes),
                })}
              </p>
            </div>
          </div>
        </section>

        <section className="aegis-card flex flex-col gap-2.5 rounded-[24px] p-5 lg:col-span-7">
          <div className="flex items-center gap-2">
            <Network className="aegis-text-primary h-4 w-4" />
            <h3 className="aegis-text-primary text-sm font-semibold">
              {t.platform.networkAdaptersTitle}
            </h3>
          </div>
          <div className="aegis-scroll max-h-40 space-y-2 overflow-y-auto pr-1">
            {data.adapters.slice(0, 6).map((adapter) => (
              <div
                key={adapter.name}
                className="aegis-subtle-surface flex flex-wrap items-center justify-between gap-2 rounded-2xl px-3.5 py-2 text-xs"
              >
                <div className="min-w-0">
                  <div className="flex items-center gap-2">
                    <span className="aegis-text-primary font-semibold">{adapter.name}</span>
                    <span
                      className={`rounded-full px-2 py-0.5 text-[9px] font-bold ${
                        adapter.isActive
                          ? "bg-emerald-500/15 text-emerald-600"
                          : "bg-zinc-500/10 text-zinc-500"
                      }`}
                    >
                      {adapter.isActive ? "ACTIVE" : "IDLE"}
                    </span>
                  </div>
                  <p className="aegis-text-muted font-mono text-[10px]">
                    {adapter.ipv4List.join(", ") || t.details.noIpv4} · MAC {adapter.macAddress}
                  </p>
                </div>
                <div className="flex items-center gap-3 text-[11px] tabular-nums">
                  <span className="aegis-text-primary font-semibold">
                    ↓ {formatBps(adapter.downloadBps)}
                  </span>
                  <span className="aegis-text-secondary">
                    ↑ {formatBps(adapter.uploadBps)}
                  </span>
                </div>
              </div>
            ))}
          </div>
        </section>
      </div>

      {/* Top Bandwidth Hogs Leaderboard */}
      <section className="aegis-card flex flex-col gap-3 rounded-[24px] p-5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <Gauge className="aegis-text-primary h-4 w-4" />
            <h3 className="aegis-text-primary text-sm font-semibold">
              {t.details.topBandwidthTitle}
            </h3>
          </div>
          <span className="aegis-subtle-surface aegis-text-secondary inline-flex items-center gap-1.5 rounded-full px-2.5 py-0.5 text-[10px] font-semibold">
            {data.measurementMode === "EXACT_ESTATS" ? (
              <>
                <ShieldCheck className="h-3 w-3 text-emerald-500" />
                {t.platform.networkPrecisionHigh}
                {data.estatsTrackedConnections ? ` · ${data.estatsTrackedConnections}` : ""}
              </>
            ) : (
              t.platform.networkEstimate
            )}
          </span>
        </div>

        {data.measurementMode !== "EXACT_ESTATS" && (
          <div className="aegis-subtle-surface flex flex-wrap items-center justify-between gap-2 rounded-2xl px-3.5 py-2 text-xs">
            <span className="aegis-text-secondary">{t.platform.networkEstimateExplain}</span>
            {canElevate && onRestartAsAdmin && (
              <button
                type="button"
                onClick={onRestartAsAdmin}
                className="rounded-full bg-[#141416] px-3 py-1 text-[11px] font-semibold text-white transition hover:bg-zinc-800"
              >
                {t.platform.enableExactMbps}
              </button>
            )}
          </div>
        )}

        {data.appUsage.length === 0 ? (
          <p className="aegis-text-muted py-4 text-center text-xs">
            {t.details.noNetworkApps}
          </p>
        ) : (
          <div className="space-y-2.5">
            {data.appUsage.slice(0, 8).map((app) => {
              const barPct = Math.max(4, Math.min(100, app.sharePercent));
              return (
                <div
                  key={app.appKey}
                  className="aegis-subtle-surface flex flex-col gap-1.5 rounded-2xl px-3.5 py-2.5"
                >
                  <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
                    <div className="flex min-w-0 items-center gap-2">
                      <span className="aegis-text-primary truncate font-semibold">
                        {app.friendlyName}
                      </span>
                      <span className="aegis-subtle-surface aegis-text-muted rounded-full px-2 py-0.5 text-[10px]">
                        {app.categoryLabel}
                      </span>
                      {app.processCount > 1 && (
                        <span className="aegis-text-muted text-[10px] tabular-nums">
                          {formatMessage(t.details.processCountSuffix, {
                            count: app.processCount,
                          })}
                        </span>
                      )}
                    </div>

                    <div className="flex items-center gap-3 text-xs tabular-nums">
                      <span className="aegis-text-primary inline-flex items-center gap-0.5 font-bold">
                        <ArrowDown className="h-3 w-3 text-emerald-500" />
                        {app.downloadMbps.toFixed(1)} Mbps
                      </span>
                      <span className="aegis-text-secondary inline-flex items-center gap-0.5 font-semibold">
                        <ArrowUp className="h-3 w-3 text-sky-500" />
                        {app.uploadMbps.toFixed(1)} Mbps
                      </span>
                      <span className="aegis-text-muted text-[11px]">
                        {app.sessionTotalMb >= 1024
                          ? `${(app.sessionTotalMb / 1024).toFixed(2)} GB`
                          : `${app.sessionTotalMb.toFixed(1)} MB`}
                      </span>
                    </div>
                  </div>

                  <div className="h-1.5 w-full overflow-hidden rounded-full bg-zinc-500/15">
                    <div
                      className="h-full rounded-full bg-sky-500 transition-all duration-300"
                      style={{ width: `${barPct}%` }}
                    />
                  </div>

                  <div className="aegis-text-muted flex items-center justify-between text-[10px]">
                    <span>{app.plainStatus}</span>
                    <span className="tabular-nums">
                      {formatMessage(t.details.shareAndConnections, {
                        share: app.sharePercent.toFixed(0),
                        count: app.activeConnections,
                      })}
                    </span>
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </section>

      {/* Active TCP/UDP Connections Table */}
      <section className="aegis-card overflow-hidden rounded-[24px]">
        <div className="flex flex-wrap items-center justify-between gap-3 border-b border-zinc-500/12 p-4">
          <div className="flex items-center gap-2">
            <Globe className="aegis-text-primary h-4 w-4" />
            <h3 className="aegis-text-primary text-sm font-semibold">
              {formatMessage(t.details.activeConnectionsTitle, {
                count: filteredConnections.length,
              })}
            </h3>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <div className="aegis-subtle-surface flex items-center gap-2 rounded-full px-3 py-1.5">
              <Search className="aegis-text-muted h-3.5 w-3.5" />
              <input
                type="text"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                placeholder={t.details.searchConnectionsPlaceholder}
                className="aegis-text-primary w-44 bg-transparent text-xs outline-none placeholder:text-zinc-400"
              />
            </div>

            {(["ALL", "ESTABLISHED", "LISTEN"] as const).map((st) => (
              <button
                key={st}
                type="button"
                onClick={() => setStateFilter(st)}
                className={`rounded-full px-3 py-1 text-[11px] font-semibold transition ${
                  stateFilter === st
                    ? "bg-[#141416] text-white"
                    : "aegis-subtle-surface aegis-text-secondary"
                }`}
              >
                {st}
              </button>
            ))}
          </div>
        </div>

        <div className="aegis-scroll max-h-[380px] overflow-x-auto overflow-y-auto">
          <table className="w-full min-w-[680px] text-left text-xs">
            <thead className="sticky top-0 z-10 border-b border-zinc-500/12 bg-zinc-500/10 backdrop-blur-md">
              <tr className="aegis-text-muted text-[10px] font-bold tracking-wider uppercase">
                <th className="px-4 py-2.5">{t.details.colProcess}</th>
                <th className="px-3 py-2.5">{t.details.colServicesPurpose}</th>
                <th className="px-3 py-2.5">{t.details.colLocal}</th>
                <th className="px-3 py-2.5">{t.details.colRemote}</th>
                <th className="px-4 py-2.5 text-right">{t.details.colStatus}</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-zinc-500/10">
              {filteredConnections.slice(0, 140).map((conn, idx) => (
                <tr
                  key={`${conn.protocol}-${conn.pid}-${conn.localPort}-${conn.remotePort}-${idx}`}
                  className="hover:bg-zinc-500/6"
                >
                  <td className="px-4 py-2">
                    <span className="aegis-text-primary font-semibold">{conn.processName}</span>
                    <span className="aegis-text-muted ml-1.5 font-mono text-[10px]">
                      #{conn.pid}
                    </span>
                  </td>
                  <td className="aegis-text-secondary px-3 py-2">{conn.serviceHint}</td>
                  <td className="aegis-text-primary px-3 py-2 font-mono text-[11px] tabular-nums">
                    {conn.protocol} {conn.localAddr}:{conn.localPort}
                  </td>
                  <td className="aegis-text-secondary px-3 py-2 font-mono text-[11px] tabular-nums">
                    {conn.remotePort > 0 ? `${conn.remoteAddr}:${conn.remotePort}` : "—"}
                  </td>
                  <td className="px-4 py-2 text-right">
                    <span
                      className={`rounded-full px-2 py-0.5 text-[10px] font-bold ${
                        conn.state === "ESTABLISHED"
                          ? "bg-emerald-500/15 text-emerald-600"
                          : conn.state === "LISTEN"
                            ? "bg-sky-500/15 text-sky-600"
                            : "aegis-subtle-surface aegis-text-muted"
                      }`}
                    >
                      {conn.state}
                    </span>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>
    </div>
  );
}
