import { useMemo, useState } from "react";
import {
  Lock,
  Play,
  Power,
  RotateCw,
  Search,
  Server,
  Shield,
  Sparkles,
  Square,
} from "lucide-react";
import { useI18n } from "../../i18n/I18nContext";
import type {
  DiagnosticTriggerContext,
  StartupAppEntry,
  StartupServicesSnapshot,
  WindowsServiceEntry,
} from "../../types/agent";

interface StartupServicesSubTabProps {
  data: StartupServicesSnapshot | null;
  onToggleStartup: (id: string, enabled: boolean) => void;
  onControlService: (serviceName: string, action: "start" | "stop" | "restart") => void;
  onRestartAsAdmin: () => void;
  onAnalyzeWithAI: (ctx: DiagnosticTriggerContext) => void;
}

export function StartupServicesSubTab({
  data,
  onToggleStartup,
  onControlService,
  onRestartAsAdmin,
  onAnalyzeWithAI,
}: StartupServicesSubTabProps) {
  const { t } = useI18n();
  const [section, setSection] = useState<"startup" | "services">("startup");
  const [svcQuery, setSvcQuery] = useState("");
  const [svcFilter, setSvcFilter] = useState<"ALL" | "RUNNING" | "STOPPED">("ALL");
  const [svcLimit, setSvcLimit] = useState<number>(35);
  const [confirmStartup, setConfirmStartup] = useState<StartupAppEntry | null>(null);
  const [confirmService, setConfirmService] = useState<{
    svc: WindowsServiceEntry;
    action: "start" | "stop" | "restart";
  } | null>(null);

  const filteredServices = useMemo(() => {
    if (!data) return [];
    const q = svcQuery.trim().toLowerCase();
    return data.services
      .filter((s) => (svcFilter === "ALL" ? true : s.status === svcFilter))
      .filter(
        (s) =>
          !q ||
          s.serviceName.toLowerCase().includes(q) ||
          s.displayName.toLowerCase().includes(q) ||
          s.plainPurpose.toLowerCase().includes(q),
      );
  }, [data, svcFilter, svcQuery]);

  if (!data) {
    return (
      <div className="aegis-card flex min-h-[280px] items-center justify-center rounded-[24px] p-8 text-xs aegis-text-muted">
        {t.details.loadingStartup}
      </div>
    );
  }

  return (
    <div className="flex flex-col gap-4">
      {/* Header Switcher */}
      <div className="aegis-card flex flex-wrap items-center justify-between gap-3 rounded-[24px] p-4">
        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={() => setSection("startup")}
            className={`inline-flex items-center gap-2 rounded-full px-4 py-1.5 text-xs font-semibold transition ${
              section === "startup"
                ? "bg-[#141416] text-white"
                : "aegis-subtle-surface aegis-text-secondary"
            }`}
          >
            <Power className="h-3.5 w-3.5" />
            Startup Apps ({data.startupApps.length})
          </button>
          <button
            type="button"
            onClick={() => setSection("services")}
            className={`inline-flex items-center gap-2 rounded-full px-4 py-1.5 text-xs font-semibold transition ${
              section === "services"
                ? "bg-[#141416] text-white"
                : "aegis-subtle-surface aegis-text-secondary"
            }`}
          >
            <Server className="h-3.5 w-3.5" />
            {t.details.servicesRunning
              .replace("{active}", String(data.runningServicesCount))
              .replace("{total}", String(data.services.length))}
          </button>
        </div>

        <button
          type="button"
          onClick={() =>
            onAnalyzeWithAI({
              sourceTab: "startup",
              title: `Startup Apps Audit (${data.enabledStartupCount} enabled)`,
              summary: `${data.enabledStartupCount} startup apps enabled and ${data.runningServicesCount} Windows services running.`,
            })
          }
          className="inline-flex items-center gap-1.5 rounded-full bg-[#141416] px-3.5 py-1.5 text-xs font-semibold text-white transition hover:bg-zinc-800"
        >
          <Sparkles className="h-3.5 w-3.5" />
          Analyze with Aegis AI
        </button>
      </div>

      {!data.isAdmin && (
        <div className="flex flex-wrap items-center justify-between gap-3 rounded-[20px] border border-amber-500/30 bg-amber-500/12 px-4 py-2.5 text-xs">
          <div className="flex items-center gap-2 text-amber-700">
            <Shield className="h-4 w-4 shrink-0" />
            <span>
              Standard Mode: User startup apps (HKCU) can be toggled directly. Changing HKLM or
              starting/stopping Windows Services requires Administrator Mode.
            </span>
          </div>
          <button
            type="button"
            onClick={onRestartAsAdmin}
            className="rounded-full bg-[#141416] px-3 py-1 text-[11px] font-semibold text-white hover:bg-zinc-800"
          >
            Restart as Administrator
          </button>
        </div>
      )}

      {section === "startup" ? (
        <div className="aegis-card overflow-hidden rounded-[24px]">
          {data.startupApps.length === 0 ? (
            <p className="aegis-text-muted py-12 text-center text-xs">
              No startup apps found in HKCU / HKLM / Startup Folder.
            </p>
          ) : (
            <div className="divide-y divide-zinc-500/10">
              {data.startupApps.map((app) => (
                <div
                  key={app.id}
                  className="flex flex-wrap items-center justify-between gap-3 px-5 py-3.5"
                >
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="aegis-text-primary text-sm font-semibold">{app.name}</span>
                      <span className="aegis-subtle-surface aegis-text-secondary rounded-full px-2 py-0.5 text-[10px] font-semibold">
                        {app.location}
                      </span>
                      <span
                        className={`rounded-full px-2 py-0.5 text-[10px] font-bold ${
                          app.impactHint === "High"
                            ? "bg-rose-500/15 text-rose-500"
                            : app.impactHint === "Medium"
                              ? "bg-amber-500/15 text-amber-600"
                              : "bg-emerald-500/12 text-emerald-600"
                        }`}
                      >
                        Impact: {app.impactHint}
                      </span>
                    </div>
                    <p className="aegis-text-muted mt-1 truncate font-mono text-[11px]">
                      {app.command}
                    </p>
                  </div>

                  <button
                    type="button"
                    disabled={!app.canToggle}
                    onClick={() => setConfirmStartup(app)}
                    title={
                      app.canToggle
                        ? "Click to toggle Startup status (StartupApproved)"
                        : "Requires Administrator or folder-based startup"
                    }
                    className={`shrink-0 rounded-full px-3.5 py-1.5 text-xs font-semibold transition disabled:cursor-not-allowed disabled:opacity-45 ${
                      app.enabled
                        ? "bg-[#141416] text-white hover:bg-zinc-800"
                        : "aegis-subtle-surface aegis-text-secondary hover:opacity-80"
                    }`}
                  >
                    {app.enabled ? "Enabled" : "Disabled"}
                  </button>
                </div>
              ))}
            </div>
          )}
        </div>
      ) : (
        <div className="aegis-card overflow-hidden rounded-[24px]">
          <div className="flex flex-wrap items-center justify-between gap-3 border-b border-zinc-500/12 p-4">
            <div className="aegis-subtle-surface flex min-w-[220px] flex-1 items-center gap-2 rounded-full px-3.5 py-1.5">
              <Search className="aegis-text-muted h-3.5 w-3.5" />
              <input
                type="text"
                value={svcQuery}
                onChange={(e) => setSvcQuery(e.target.value)}
                placeholder={t.details.searchServices}
                className="aegis-text-primary w-full bg-transparent text-xs outline-none placeholder:text-zinc-400"
              />
            </div>

            <div className="flex items-center gap-1.5">
              {(["ALL", "RUNNING", "STOPPED"] as const).map((st) => (
                <button
                  key={st}
                  type="button"
                  onClick={() => setSvcFilter(st)}
                  className={`rounded-full px-3 py-1 text-[11px] font-semibold transition ${
                    svcFilter === st
                      ? "bg-[#141416] text-white"
                      : "aegis-subtle-surface aegis-text-secondary"
                  }`}
                >
                  {st}
                </button>
              ))}
            </div>
          </div>

          <div className="aegis-scroll max-h-[460px] overflow-x-auto overflow-y-auto">
            <table className="w-full min-w-[700px] text-left text-xs">
              <thead className="sticky top-0 z-10 border-b border-zinc-500/12 bg-zinc-500/10 backdrop-blur-md">
                <tr className="aegis-text-muted text-[10px] font-bold tracking-wider uppercase">
                  <th className="px-4 py-2.5">{t.details.servicesPurpose}</th>
                  <th className="px-3 py-2.5">Startup</th>
                  <th className="px-3 py-2.5">Status</th>
                  <th className="px-4 py-2.5 text-right">{t.details.control}</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-zinc-500/10">
                {filteredServices.slice(0, svcLimit).map((svc) => (
                  <tr key={svc.serviceName} className="hover:bg-zinc-500/6">
                    <td className="max-w-[360px] px-4 py-2.5">
                      <div className="flex items-center gap-2">
                        <span className="aegis-text-primary truncate font-semibold">
                          {svc.displayName}
                        </span>
                        <span className="aegis-text-muted font-mono text-[10px]">
                          {svc.serviceName}
                        </span>
                        {svc.isProtected && (
                          <span className="inline-flex items-center gap-1 rounded-full border border-zinc-500/25 bg-zinc-500/10 px-2 py-0.5 text-[9px] font-bold text-zinc-500">
                            <Lock className="h-2.5 w-2.5" />
                            Core
                          </span>
                        )}
                      </div>
                      <p className="aegis-text-muted mt-0.5 truncate text-[11px]">
                        {svc.plainPurpose}
                      </p>
                    </td>
                    <td className="aegis-text-secondary px-3 py-2.5">{svc.startType}</td>
                    <td className="px-3 py-2.5">
                      <span
                        className={`rounded-full px-2.5 py-0.5 text-[10px] font-bold ${
                          svc.status === "RUNNING"
                            ? "bg-emerald-500/15 text-emerald-600"
                            : "aegis-subtle-surface aegis-text-muted"
                        }`}
                      >
                        {svc.status}
                        {svc.pid ? ` · #${svc.pid}` : ""}
                      </span>
                    </td>
                    <td className="px-4 py-2.5">
                      <div className="flex items-center justify-end gap-1.5">
                        {svc.status !== "RUNNING" ? (
                          <button
                            type="button"
                            disabled={svc.isProtected}
                            onClick={() => setConfirmService({ svc, action: "start" })}
                            title="Start Service"
                            className="aegis-subtle-surface aegis-text-primary inline-flex h-7 w-7 items-center justify-center rounded-full disabled:opacity-30"
                          >
                            <Play className="h-3.5 w-3.5" />
                          </button>
                        ) : (
                          <>
                            <button
                              type="button"
                              disabled={svc.isProtected}
                              onClick={() => setConfirmService({ svc, action: "restart" })}
                              title={t.details.restartService}
                              className="aegis-subtle-surface aegis-text-primary inline-flex h-7 w-7 items-center justify-center rounded-full disabled:opacity-30"
                            >
                              <RotateCw className="h-3.5 w-3.5" />
                            </button>
                            <button
                              type="button"
                              disabled={svc.isProtected}
                              onClick={() => setConfirmService({ svc, action: "stop" })}
                              title={t.details.stopService}
                              className="inline-flex h-7 w-7 items-center justify-center rounded-full border border-rose-500/25 bg-rose-500/10 text-rose-500 disabled:opacity-30"
                            >
                              <Square className="h-3 w-3" />
                            </button>
                          </>
                        )}
                      </div>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          {filteredServices.length > svcLimit && (
            <div className="flex items-center justify-center gap-2 border-t border-zinc-500/12 p-3">
              <button
                type="button"
                onClick={() => setSvcLimit((n) => n + 35)}
                className="aegis-subtle-surface aegis-text-primary rounded-full px-4 py-1.5 text-xs font-semibold transition hover:opacity-85"
              >
                {t.details.showMore} ({t.details.remainingCount.replace("{count}", String(filteredServices.length - svcLimit))})
              </button>
              <button
                type="button"
                onClick={() => setSvcLimit(filteredServices.length)}
                className="aegis-text-secondary rounded-full px-3 py-1.5 text-xs font-semibold hover:underline"
              >
                {t.details.showAll}
              </button>
            </div>
          )}
        </div>
      )}

      {/* Confirmation Dialog for Startup Toggle */}
      {confirmStartup && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/30 p-4 backdrop-blur-sm"
          onClick={() => setConfirmStartup(null)}
        >
          <div
            className="aegis-sticky-glass w-full max-w-md rounded-[24px] p-5"
            onClick={(e) => e.stopPropagation()}
          >
            <h3 className="aegis-text-primary text-sm font-bold">
              {confirmStartup.enabled ? "Disable" : "Enable"} Startup:{" "}
              {confirmStartup.name}
            </h3>
            <p className="aegis-text-secondary mt-1.5 text-xs leading-relaxed">
              Entry in <code>StartupApproved\Run</code> ({confirmStartup.location}) will be updated
              safely and can be reverted anytime.
            </p>
            <div className="mt-4 flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setConfirmStartup(null)}
                className="aegis-subtle-surface aegis-text-primary rounded-full px-4 py-1.5 text-xs font-semibold"
              >
                Cancel
              </button>
              <button
                type="button"
                onClick={() => {
                  const target = confirmStartup;
                  setConfirmStartup(null);
                  onToggleStartup(target.id, !target.enabled);
                }}
                className="rounded-full bg-[#141416] px-4 py-1.5 text-xs font-semibold text-white"
              >
                Confirm
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Confirmation Dialog for Service Control */}
      {confirmService && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/30 p-4 backdrop-blur-sm"
          onClick={() => setConfirmService(null)}
        >
          <div
            className="aegis-sticky-glass w-full max-w-md rounded-[24px] p-5"
            onClick={(e) => e.stopPropagation()}
          >
            <h3 className="aegis-text-primary text-sm font-bold">
              {t.details.confirmService
                .replace("{action}", confirmService.action.toUpperCase())
                .replace("{name}", confirmService.svc.displayName)}
            </h3>
            <p className="aegis-text-secondary mt-1.5 text-xs leading-relaxed">
              {confirmService.svc.plainPurpose} (Service ID:{" "}
              <code>{confirmService.svc.serviceName}</code>).
            </p>
            <div className="mt-4 flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setConfirmService(null)}
                className="aegis-subtle-surface aegis-text-primary rounded-full px-4 py-1.5 text-xs font-semibold"
              >
                Cancel
              </button>
              <button
                type="button"
                onClick={() => {
                  const { svc, action } = confirmService;
                  setConfirmService(null);
                  onControlService(svc.serviceName, action);
                }}
                className="rounded-full bg-[#141416] px-4 py-1.5 text-xs font-semibold text-white"
              >
                Confirm
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
