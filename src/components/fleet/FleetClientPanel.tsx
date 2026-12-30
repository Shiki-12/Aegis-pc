import { CheckCircle2, Cpu, Laptop, Loader2, Power, ShieldAlert } from "lucide-react";
import { useI18n } from "../../i18n/I18nContext";
import type { FleetStatusSnapshot } from "../../types/agent";

interface FleetClientPanelProps {
  status: FleetStatusSnapshot;
  onDisconnect: () => void;
}

export function FleetClientPanel({ status, onDisconnect }: FleetClientPanelProps) {
  const { t } = useI18n();
  const hw = status.localHardware;

  return (
    <div className="mx-auto flex max-w-4xl flex-col gap-5 pb-6">
      <section className="aegis-obsidian flex flex-wrap items-center justify-between gap-4 rounded-[24px] p-5">
        <div className="flex items-center gap-3.5">
          <div className="flex h-11 w-11 items-center justify-center rounded-2xl bg-emerald-500/18 text-emerald-400">
            {status.clientWaitingApproval ? (
              <Loader2 className="h-5.5 w-5.5 animate-spin text-amber-400" />
            ) : status.clientConnected ? (
              <CheckCircle2 className="h-5.5 w-5.5" />
            ) : (
              <ShieldAlert className="h-5.5 w-5.5 text-amber-400" />
            )}
          </div>
          <div>
            <p className="text-[11px] uppercase tracking-wider text-zinc-400">
              {status.clientWaitingApproval ? t.fleet.waitingApprovalTitle : t.fleet.managedBy}
            </p>
            <h2 className="text-lg font-bold text-white">
              {status.clientServerName || t.fleet.serverFallback}
            </h2>
            <p className="font-mono text-[11px] text-zinc-400">
              {status.clientWaitingApproval
                ? t.fleet.waitingApprovalSub
                : `${status.clientServerUrl} • ${t.fleet.heartbeatLabel} ${status.clientLastHeartbeatAt || t.fleet.reconnecting}`}
            </p>
          </div>
        </div>

        <div className="flex flex-col items-end gap-1.5">
          <button
            type="button"
            onClick={onDisconnect}
            className="inline-flex items-center gap-1.5 rounded-full border border-rose-500/40 bg-rose-500/15 px-4 py-2 text-xs font-semibold text-rose-200 hover:bg-rose-500/25"
          >
            <Power className="h-3.5 w-3.5" />
            {status.clientWaitingApproval ? t.fleet.cancelRequestBtn : t.fleet.disconnectBtn}
          </button>
          <span className="text-[10px] text-zinc-400">{t.fleet.roleLockedServer}</span>
        </div>
      </section>

      {status.clientError && (
        <div className="rounded-2xl border border-amber-500/35 bg-amber-500/14 px-4 py-2.5 text-xs text-amber-600">
          {status.clientError}
        </div>
      )}

      <div className="grid grid-cols-1 gap-4 lg:grid-cols-12">
        <section className="aegis-card flex flex-col gap-3 rounded-[22px] p-5 lg:col-span-5">
          <h3 className="aegis-text-primary flex items-center gap-2 text-sm font-bold">
            <Laptop className="h-4 w-4" />
            {t.fleet.sharedSpecsTitle}
          </h3>
          {hw ? (
            <div className="space-y-2 text-xs">
              <div className="aegis-subtle-surface rounded-xl p-3">
                <p className="aegis-text-muted text-[10px]">{t.fleet.deviceLabel}</p>
                <p className="aegis-text-primary font-semibold">
                  {status.clientDisplayName || hw.computerName} ({hw.manufacturer} {hw.model})
                </p>
              </div>
              <div className="aegis-subtle-surface rounded-xl p-3">
                <p className="aegis-text-muted flex items-center gap-1 text-[10px]">
                  <Cpu className="h-3 w-3" />
                  {t.fleet.cpuRamLabel}
                </p>
                <p className="aegis-text-primary font-semibold">{hw.cpuModel}</p>
                <p className="aegis-text-secondary text-[11px]">{hw.ramSummary}</p>
              </div>
              <div className="aegis-subtle-surface rounded-xl p-3">
                <p className="aegis-text-muted text-[10px]">{t.fleet.gpuLabel}</p>
                <p className="aegis-text-primary font-semibold">{hw.gpuName}</p>
              </div>
            </div>
          ) : null}
        </section>

        <section className="aegis-card flex flex-col gap-3 rounded-[22px] p-5 lg:col-span-7">
          <h3 className="aegis-text-primary text-sm font-bold">{t.fleet.adminActionsTitle}</h3>
          {status.clientAdminNotices.length === 0 ? (
            <p className="aegis-text-muted py-10 text-center text-xs">{t.fleet.noAdminActions}</p>
          ) : (
            <div className="aegis-scroll max-h-72 space-y-2 overflow-y-auto pr-1">
              {status.clientAdminNotices.map((n) => (
                <div key={n.id} className="aegis-subtle-surface rounded-2xl p-3.5 text-xs">
                  <div className="flex items-center justify-between gap-2">
                    <span className="aegis-text-primary font-bold">{n.title}</span>
                    <span className="aegis-text-muted font-mono text-[10px]">{n.timestamp}</span>
                  </div>
                  <p className="aegis-text-secondary mt-1">{n.message}</p>
                </div>
              ))}
            </div>
          )}
        </section>
      </div>
    </div>
  );
}
