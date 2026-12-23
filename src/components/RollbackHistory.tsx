import { useState } from "react";
import {
  CheckCircle2,
  Database,
  History,
  Plus,
  RotateCcw,
  ShieldAlert,
  ShieldPlus,
} from "lucide-react";
import type { RollbackSession } from "../types/agent";

interface RollbackHistoryProps {
  sessions: RollbackSession[];
  isAdmin?: boolean;
  onRollback: (sessionId: string) => void;
  onCreateRestorePoint?: (description: string) => Promise<string>;
}

export function RollbackHistory({
  sessions,
  isAdmin = false,
  onRollback,
  onCreateRestorePoint,
}: RollbackHistoryProps) {
  const [confirmingId, setConfirmingId] = useState<string | null>(null);
  const [rpOpen, setRpOpen] = useState(false);
  const [rpDesc, setRpDesc] = useState("AegisPC Manual Checkpoint");
  const [rpBusy, setRpBusy] = useState(false);
  const [rpNotice, setRpNotice] = useState<{ kind: "ok" | "err"; text: string } | null>(null);

  const handleSubmitRestorePoint = async () => {
    if (!onCreateRestorePoint) return;
    setRpBusy(true);
    setRpNotice(null);
    try {
      const msg = await onCreateRestorePoint(rpDesc.trim() || "AegisPC Manual Checkpoint");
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
            <h2 className="text-sm font-bold text-white">History &amp; One-Click Rollback</h2>
            <p className="text-xs text-zinc-400">
              Snapshot tersimpan permanen di{" "}
              <code className="text-zinc-200">%APPDATA%\AegisPC\aegis.db</code>
            </p>
          </div>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <span className="inline-flex items-center gap-1.5 rounded-full bg-white/10 px-3 py-1.5 text-[11px] font-semibold text-zinc-200 tabular-nums">
            <Database className="h-3.5 w-3.5" />
            {sessions.length} Sesi
          </span>
          {onCreateRestorePoint && (
            <button
              type="button"
              onClick={() => {
                setRpNotice(null);
                setRpOpen((o) => !o);
              }}
              className="inline-flex items-center gap-1.5 rounded-full bg-white px-3.5 py-1.5 text-xs font-bold text-[#141416] transition hover:bg-zinc-200"
            >
              <Plus className="h-3.5 w-3.5" />
              Buat Restore Point
            </button>
          )}
        </div>
      </section>

      {rpOpen && (
        <section className="aegis-card flex flex-col gap-3 rounded-[20px] p-4">
          <div className="flex items-center gap-2">
            <ShieldPlus className="h-4 w-4 text-emerald-500" />
            <h3 className="aegis-text-primary text-xs font-bold">
              Buat Windows System Restore Point Manual
            </h3>
          </div>
          {!isAdmin && (
            <p className="rounded-xl border border-amber-500/30 bg-amber-500/12 px-3 py-2 text-[11px] text-amber-600">
              Mode Administrator diperlukan untuk membuat System Restore Point asli di Windows.
            </p>
          )}
          <div className="flex flex-wrap items-center gap-2">
            <input
              type="text"
              value={rpDesc}
              maxLength={64}
              onChange={(e) => setRpDesc(e.target.value)}
              placeholder="Deskripsi checkpoint..."
              className="aegis-subtle-surface aegis-text-primary min-w-[220px] flex-1 rounded-full px-4 py-2 text-xs outline-none"
            />
            <button
              type="button"
              disabled={rpBusy || !isAdmin}
              onClick={() => void handleSubmitRestorePoint()}
              className="rounded-full bg-[#141416] px-4 py-2 text-xs font-semibold text-white transition hover:bg-zinc-800 disabled:opacity-45"
            >
              {rpBusy ? "Membuat..." : "Simpan Checkpoint"}
            </button>
            <button
              type="button"
              onClick={() => setRpOpen(false)}
              className="aegis-text-secondary rounded-full px-3 py-2 text-xs font-semibold"
            >
              Batal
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

      {sessions.length === 0 ? (
        <div className="aegis-card flex min-h-[280px] flex-col items-center justify-center rounded-[24px] p-8 text-center">
          <History className="aegis-text-muted h-7 w-7 opacity-60" />
          <h3 className="aegis-text-primary mt-3 text-sm font-bold">
            Belum Ada Riwayat Pemulihan
          </h3>
          <p className="aegis-text-muted mt-1 max-w-sm text-xs">
            Setiap aksi pemeliharaan (Cleaner, Power Plan, winget, Restore Point) akan tercatat permanen di database lokal SQLite untuk pemulihan aman.
          </p>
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
                          ? "Rolled Back"
                          : session.canRollback
                            ? "Dapat Rollback"
                            : "Tercatat"}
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
                        Rollback Perubahan
                      </button>
                    )}

                    {isConfirming && (
                      <div className="flex flex-wrap items-center gap-2 rounded-full border border-amber-500/35 bg-amber-500/14 px-3 py-1.5">
                        <ShieldAlert className="h-3.5 w-3.5 text-amber-600" />
                        <span className="aegis-text-primary text-[11px] font-semibold">
                          Pulihkan snapshot?
                        </span>
                        <button
                          type="button"
                          onClick={() => {
                            setConfirmingId(null);
                            onRollback(session.id);
                          }}
                          className="rounded-full bg-[#141416] px-3 py-1 text-[11px] font-bold text-white hover:bg-zinc-800"
                        >
                          Ya, Rollback
                        </button>
                        <button
                          type="button"
                          onClick={() => setConfirmingId(null)}
                          className="aegis-text-secondary rounded-full px-2 py-1 text-[11px] font-semibold"
                        >
                          Batal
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
