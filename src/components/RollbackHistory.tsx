import { useEffect, useMemo, useState } from "react";
import {
  CheckCircle2,
  Database,
  Download,
  History,
  Plus,
  RotateCcw,
  Search,
  ShieldAlert,
  ShieldPlus,
  Terminal,
} from "lucide-react";
import { useI18n } from "../i18n/I18nContext";
import { aegisBridge } from "../services/aegisBridge";
import type { DbAuditLog, RollbackSession } from "../types/agent";

interface RollbackHistoryProps {
  sessions: RollbackSession[];
  isAdmin?: boolean;
  restorePointsSupported?: boolean;
  onRollback: (sessionId: string) => void;
  onCreateRestorePoint?: (description: string) => Promise<string>;
}

type HistoryTab = "sessions" | "audit";

export function RollbackHistory({
  sessions,
  isAdmin = false,
  restorePointsSupported = false,
  onRollback,
  onCreateRestorePoint,
}: RollbackHistoryProps) {
  const { t } = useI18n();
  const [activeTab, setActiveTab] = useState<HistoryTab>("sessions");
  const [confirmingId, setConfirmingId] = useState<string | null>(null);
  const [rpOpen, setRpOpen] = useState(false);
  const [rpDesc, setRpDesc] = useState(t.rollback.defaultCheckpoint);
  const [rpBusy, setRpBusy] = useState(false);
  const [rpNotice, setRpNotice] = useState<{ kind: "ok" | "err"; text: string } | null>(null);

  const [auditLogs, setAuditLogs] = useState<DbAuditLog[]>([]);
  const [auditQuery, setAuditQuery] = useState("");
  const [exportBusy, setExportBusy] = useState(false);
  const [exportNotice, setExportNotice] = useState<string | null>(null);

  useEffect(() => {
    if (activeTab !== "audit") return;
    void aegisBridge
      .getDbAuditLogs(200)
      .then(setAuditLogs)
      .catch(() => {});
  }, [activeTab]);

  const filteredLogs = useMemo(() => {
    const q = auditQuery.trim().toLowerCase();
    if (!q) return auditLogs;
    return auditLogs.filter(
      (l) =>
        l.toolName.toLowerCase().includes(q) ||
        l.actor.toLowerCase().includes(q) ||
        l.tier.toLowerCase().includes(q) ||
        l.resultSummary.toLowerCase().includes(q),
    );
  }, [auditLogs, auditQuery]);

  const handleExport = async (format: "csv" | "json") => {
    setExportBusy(true);
    setExportNotice(null);
    try {
      const savedPath = await aegisBridge.exportAuditLogsFile(format, 500);
      setExportNotice(`${t.rollback.exportSaved}: ${savedPath}`);
    } catch (err) {
      setExportNotice(err instanceof Error ? err.message : String(err));
    } finally {
      setExportBusy(false);
    }
  };

  const handleSubmitRestorePoint = async () => {
    if (!onCreateRestorePoint) return;
    setRpBusy(true);
    setRpNotice(null);
    try {
      const msg = await onCreateRestorePoint(rpDesc.trim() || t.rollback.defaultCheckpoint);
      setRpNotice({ kind: "ok", text: msg });
      setRpOpen(false);
    } catch (err) {
      setRpNotice({ kind: "err", text: err instanceof Error ? err.message : String(err) });
    } finally {
      setRpBusy(false);
    }
  };

  return (
    <div className="flex flex-col gap-5 pb-6">
      <section className="aegis-obsidian flex flex-wrap items-center justify-between gap-3 rounded-[24px] p-5">
        <div className="flex items-center gap-3">
          <div className="flex h-10 w-10 shrink-0 items-center justify-center rounded-2xl bg-white/12 text-white">
            <History className="h-5 w-5" />
          </div>
          <div>
            <h2 className="text-sm font-bold text-white">{t.rollback.title}</h2>
            <p className="text-xs text-zinc-400">
              {t.rollback.subtitle}{" "}
              <code className="text-zinc-200">
                {restorePointsSupported ? "%APPDATA%\\AegisPC\\aegis.db" : "aegis.db"}
              </code>{" "}
              <span className="text-zinc-500">({t.platform.dbLocationNote})</span>
            </p>
          </div>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <span className="inline-flex items-center gap-1.5 rounded-full bg-white/10 px-3 py-1.5 text-[11px] font-semibold text-zinc-200 tabular-nums">
            <Database className="h-3.5 w-3.5" />
            {sessions.length} {t.rollback.sessionsCount}
          </span>
          {onCreateRestorePoint && restorePointsSupported && (
            <button
              type="button"
              onClick={() => {
                setRpNotice(null);
                setRpOpen((o) => !o);
              }}
              className="inline-flex items-center gap-1.5 rounded-full bg-white px-3.5 py-1.5 text-xs font-bold text-[#141416] transition hover:bg-zinc-200"
            >
              <Plus className="h-3.5 w-3.5" />
              {t.rollback.createRestorePoint}
            </button>
          )}
        </div>
      </section>

      {/* Segmented Switcher */}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="aegis-card inline-flex items-center gap-1 rounded-full p-1 text-xs font-semibold">
          <button
            type="button"
            onClick={() => setActiveTab("sessions")}
            className={`inline-flex items-center gap-1.5 rounded-full px-4 py-1.5 transition ${
              activeTab === "sessions" ? "bg-[#141416] text-white" : "aegis-text-secondary"
            }`}
          >
            <History className="h-3.5 w-3.5" />
            {t.rollback.tabSessions}
          </button>
          <button
            type="button"
            onClick={() => setActiveTab("audit")}
            className={`inline-flex items-center gap-1.5 rounded-full px-4 py-1.5 transition ${
              activeTab === "audit" ? "bg-[#141416] text-white" : "aegis-text-secondary"
            }`}
          >
            <Terminal className="h-3.5 w-3.5" />
            {t.rollback.tabAuditLogs}
          </button>
        </div>

        {activeTab === "audit" && (
          <div className="flex flex-wrap items-center gap-2">
            <div className="aegis-card flex items-center gap-2 rounded-full px-3.5 py-1.5">
              <Search className="aegis-text-muted h-3.5 w-3.5" />
              <input
                type="text"
                value={auditQuery}
                onChange={(e) => setAuditQuery(e.target.value)}
                placeholder={t.rollback.searchLogsPlaceholder}
                className="aegis-text-primary w-48 bg-transparent text-xs outline-none placeholder:text-zinc-400"
              />
            </div>
            <button
              type="button"
              disabled={exportBusy}
              onClick={() => void handleExport("csv")}
              className="aegis-card aegis-text-primary inline-flex items-center gap-1.5 rounded-full px-3.5 py-1.5 text-xs font-semibold transition hover:opacity-85 disabled:opacity-50"
            >
              <Download className="h-3.5 w-3.5" />
              {t.rollback.exportCsv}
            </button>
            <button
              type="button"
              disabled={exportBusy}
              onClick={() => void handleExport("json")}
              className="aegis-card aegis-text-primary inline-flex items-center gap-1.5 rounded-full px-3.5 py-1.5 text-xs font-semibold transition hover:opacity-85 disabled:opacity-50"
            >
              <Download className="h-3.5 w-3.5" />
              {t.rollback.exportJson}
            </button>
          </div>
        )}
      </div>

      {exportNotice && activeTab === "audit" && (
        <div className="rounded-2xl border border-emerald-500/30 bg-emerald-500/12 px-4 py-2 text-xs font-medium text-emerald-600 break-all">
          {exportNotice}
        </div>
      )}

      {!restorePointsSupported && (
        <div className="aegis-subtle-surface rounded-2xl px-4 py-2.5 text-[11.5px] aegis-text-secondary">
          {t.platform.restorePointUnavailable}
        </div>
      )}

      {rpOpen && restorePointsSupported && (
        <section className="aegis-card flex flex-col gap-3 rounded-[20px] p-4">
          <div className="flex items-center gap-2">
            <ShieldPlus className="h-4 w-4 text-emerald-500" />
            <h3 className="aegis-text-primary text-xs font-bold">{t.rollback.rpTitle}</h3>
          </div>
          {!isAdmin && (
            <p className="rounded-xl border border-amber-500/30 bg-amber-500/12 px-3 py-2 text-[11px] text-amber-600">
              {t.rollback.rpAdminRequired}
            </p>
          )}
          <div className="flex flex-wrap items-center gap-2">
            <input
              type="text"
              value={rpDesc}
              maxLength={64}
              onChange={(e) => setRpDesc(e.target.value)}
              placeholder={t.rollback.rpPlaceholder}
              className="aegis-subtle-surface aegis-text-primary min-w-[220px] flex-1 rounded-full px-4 py-2 text-xs outline-none"
            />
            <button
              type="button"
              disabled={rpBusy || !isAdmin}
              onClick={() => void handleSubmitRestorePoint()}
              className="rounded-full bg-[#141416] px-4 py-2 text-xs font-semibold text-white transition hover:bg-zinc-800 disabled:opacity-45"
            >
              {rpBusy ? t.rollback.rpCreating : t.rollback.rpSave}
            </button>
            <button
              type="button"
              onClick={() => setRpOpen(false)}
              className="aegis-text-secondary rounded-full px-3 py-2 text-xs font-semibold"
            >
              {t.common.cancel}
            </button>
          </div>
        </section>
      )}

      {rpNotice && (
        <div
          className={`rounded-2xl border px-4 py-2.5 text-xs font-medium ${
            rpNotice.kind === "ok"
              ? "border-emerald-500/30 bg-emerald-500/12 text-emerald-600"
              : "border-rose-500/30 bg-rose-500/12 text-rose-600"
          }`}
        >
          {rpNotice.text}
        </div>
      )}

      {activeTab === "audit" ? (
        filteredLogs.length === 0 ? (
          <div className="aegis-card flex min-h-[240px] flex-col items-center justify-center rounded-[24px] p-8 text-center">
            <Terminal className="aegis-text-muted h-7 w-7 opacity-60" />
            <p className="aegis-text-muted mt-3 text-xs">{t.rollback.auditEmpty}</p>
          </div>
        ) : (
          <div className="aegis-card overflow-hidden rounded-[22px]">
            <div className="overflow-x-auto">
              <table className="w-full text-left text-xs">
                <thead className="border-b border-zinc-500/15 text-[10.5px] font-semibold uppercase tracking-wider aegis-text-muted">
                  <tr>
                    <th className="px-4 py-3">{t.rollback.colTime}</th>
                    <th className="px-4 py-3">{t.rollback.colTool}</th>
                    <th className="px-4 py-3">{t.rollback.colTier}</th>
                    <th className="px-4 py-3">{t.rollback.colActor}</th>
                    <th className="px-4 py-3">{t.rollback.colSummary}</th>
                    <th className="px-4 py-3 text-right">{t.rollback.colStatus}</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-zinc-500/10">
                  {filteredLogs.map((log) => (
                    <tr key={log.id} className="hover:bg-zinc-500/5">
                      <td className="aegis-text-muted whitespace-nowrap px-4 py-2.5 font-mono text-[10.5px]">
                        {log.createdAt}
                      </td>
                      <td className="aegis-text-primary whitespace-nowrap px-4 py-2.5 font-mono font-semibold">
                        {log.toolName}
                      </td>
                      <td className="whitespace-nowrap px-4 py-2.5">
                        <span className="aegis-subtle-surface aegis-text-secondary rounded-full px-2 py-0.5 text-[10px] font-semibold">
                          {log.tier}
                        </span>
                      </td>
                      <td className="aegis-text-secondary whitespace-nowrap px-4 py-2.5">
                        {log.actor}
                      </td>
                      <td className="aegis-text-secondary max-w-md truncate px-4 py-2.5">
                        {log.resultSummary}
                      </td>
                      <td className="whitespace-nowrap px-4 py-2.5 text-right">
                        <span
                          className={`rounded-full px-2 py-0.5 text-[10px] font-bold ${
                            log.success
                              ? "bg-emerald-500/15 text-emerald-600"
                              : "bg-rose-500/15 text-rose-500"
                          }`}
                        >
                          {log.success ? t.rollback.auditOk : t.rollback.auditErr}
                        </span>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </div>
        )
      ) : sessions.length === 0 ? (
        <div className="aegis-card flex min-h-[280px] flex-col items-center justify-center rounded-[24px] p-8 text-center">
          <History className="aegis-text-muted h-7 w-7 opacity-60" />
          <h3 className="aegis-text-primary mt-3 text-sm font-bold">{t.rollback.emptyTitle}</h3>
          <p className="aegis-text-muted mt-1 max-w-sm text-xs">{t.rollback.emptySub}</p>
        </div>
      ) : (
        <div className="flex flex-col gap-3">
          {sessions.map((session) => {
            const isConfirming = confirmingId === session.id;
            return (
              <article key={session.id} className="aegis-card rounded-[22px] p-4">
                <div className="flex flex-wrap items-start justify-between gap-3">
                  <div className="min-w-0 space-y-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="aegis-text-muted text-[11px] font-medium">
                        {session.executedAt}
                      </span>
                      <span className="aegis-subtle-surface aegis-text-secondary rounded-full px-2.5 py-0.5 font-mono text-[10px] font-semibold">
                        {session.snapshotId}
                      </span>
                      <span
                        className={`inline-flex items-center gap-1 rounded-full border px-2.5 py-0.5 text-[10px] font-bold ${
                          session.rolledBack
                            ? "border-amber-500/35 bg-amber-500/15 text-amber-600"
                            : session.canRollback
                              ? "border-emerald-500/30 bg-emerald-500/12 text-emerald-600"
                              : "border-zinc-500/25 bg-zinc-500/10 text-zinc-500"
                        }`}
                      >
                        <CheckCircle2 className="h-3 w-3" />
                        {session.rolledBack
                          ? t.rollback.statusRolledBack
                          : session.canRollback
                            ? t.rollback.statusCanRollback
                            : t.rollback.statusLogged}
                      </span>
                    </div>

                    <h3 className="aegis-text-primary text-sm font-bold">
                      {session.triggerTitle}
                    </h3>
                    <p className="aegis-text-secondary text-xs">{session.summaryBeforeAfter}</p>
                  </div>

                  <div className="flex shrink-0 items-center gap-2">
                    {session.canRollback && !session.rolledBack && !isConfirming && (
                      <button
                        type="button"
                        onClick={() => setConfirmingId(session.id)}
                        className="inline-flex items-center gap-1.5 rounded-full bg-[#141416] px-4 py-2 text-xs font-semibold text-white transition hover:bg-zinc-800"
                      >
                        <RotateCcw className="h-3.5 w-3.5" />
                        {t.rollback.rollbackBtn}
                      </button>
                    )}

                    {isConfirming && (
                      <div className="flex flex-wrap items-center gap-2 rounded-full border border-amber-500/35 bg-amber-500/14 px-3 py-1.5">
                        <ShieldAlert className="h-3.5 w-3.5 text-amber-600" />
                        <span className="aegis-text-primary text-[11px] font-semibold">
                          {t.rollback.confirmPrompt}
                        </span>
                        <button
                          type="button"
                          onClick={() => {
                            setConfirmingId(null);
                            onRollback(session.id);
                          }}
                          className="rounded-full bg-[#141416] px-3 py-1 text-[11px] font-bold text-white hover:bg-zinc-800"
                        >
                          {t.rollback.confirmYes}
                        </button>
                        <button
                          type="button"
                          onClick={() => setConfirmingId(null)}
                          className="aegis-text-secondary rounded-full px-2 py-1 text-[11px] font-semibold"
                        >
                          {t.common.cancel}
                        </button>
                      </div>
                    )}
                  </div>
                </div>
              </article>
            );
          })}
        </div>
      )}
    </div>
  );
}
