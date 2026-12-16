import { useMemo, useState } from "react";
import {
  FolderOpen,
  Lock,
  OctagonX,
  Search,
  ShieldAlert,
  Sparkles,
} from "lucide-react";
import type {
  DetailedProcessInfo,
  DiagnosticTriggerContext,
  ProcessesSnapshot,
} from "../../types/agent";

interface ProcessesSubTabProps {
  data: ProcessesSnapshot | null;
  onOpenLocation: (pid: number) => void;
  onTerminateProcess: (pid: number, name: string) => void;
  onAnalyzeWithAI: (ctx: DiagnosticTriggerContext) => void;
}

type GroupFilter = "ALL" | "APP" | "BACKGROUND" | "WINDOWS";
type SortKey = "memoryMb" | "cpuPercent" | "disk" | "name";

export function ProcessesSubTab({
  data,
  onOpenLocation,
  onTerminateProcess,
  onAnalyzeWithAI,
}: ProcessesSubTabProps) {
  const [query, setQuery] = useState("");
  const [groupFilter, setGroupFilter] = useState<GroupFilter>("ALL");
  const [sortBy, setSortBy] = useState<SortKey>("memoryMb");
  const [confirmKill, setConfirmKill] = useState<DetailedProcessInfo | null>(null);

  const filtered = useMemo(() => {
    if (!data) return [];
    const q = query.trim().toLowerCase();
    return data.processes
      .filter((p) => (groupFilter === "ALL" ? true : p.groupType === groupFilter))
      .filter(
        (p) =>
          !q ||
          p.name.toLowerCase().includes(q) ||
          p.friendlyName.toLowerCase().includes(q) ||
          p.plainDescription.toLowerCase().includes(q) ||
          String(p.pid).includes(q),
      )
      .sort((a, b) => {
        if (sortBy === "cpuPercent") return b.cpuPercent - a.cpuPercent;
        if (sortBy === "disk") {
          return b.diskReadKbps + b.diskWriteKbps - (a.diskReadKbps + a.diskWriteKbps);
        }
        if (sortBy === "name") return a.friendlyName.localeCompare(b.friendlyName);
        return b.memoryMb - a.memoryMb;
      });
  }, [data, groupFilter, query, sortBy]);

  if (!data) {
    return (
      <div className="aegis-card flex min-h-[280px] items-center justify-center rounded-[24px] p-8 text-xs aegis-text-muted">
        Membaca daftar proses aktif Windows...
      </div>
    );
  }

  return (
    <div className="flex flex-col gap-4">
      <div className="aegis-card flex flex-wrap items-center justify-between gap-3 rounded-[24px] p-4">
        <div className="aegis-subtle-surface flex min-w-[220px] flex-1 items-center gap-2 rounded-full px-3.5 py-2">
          <Search className="aegis-text-muted h-3.5 w-3.5 shrink-0" />
          <input
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Cari nama aplikasi, proses (.exe), atau PID..."
            className="aegis-text-primary w-full bg-transparent text-xs outline-none placeholder:text-zinc-400"
          />
        </div>

        <div className="flex flex-wrap items-center gap-1.5">
          {(
            [
              { id: "ALL", label: `Semua (${data.totalCount})` },
              { id: "APP", label: `Aplikasi (${data.appCount})` },
              { id: "BACKGROUND", label: `Latar (${data.backgroundCount})` },
              { id: "WINDOWS", label: `Windows (${data.windowsCount})` },
            ] as const
          ).map((tab) => (
            <button
              key={tab.id}
              type="button"
              onClick={() => setGroupFilter(tab.id)}
              className={`rounded-full px-3 py-1 text-[11px] font-semibold transition ${
                groupFilter === tab.id
                  ? "bg-[#141416] text-white"
                  : "aegis-subtle-surface aegis-text-secondary"
              }`}
            >
              {tab.label}
            </button>
          ))}
        </div>

        <div className="flex items-center gap-1.5 text-[11px]">
          <span className="aegis-text-muted">Urut:</span>
          {(
            [
              { id: "memoryMb", label: "RAM" },
              { id: "cpuPercent", label: "CPU" },
              { id: "disk", label: "Disk" },
              { id: "name", label: "Nama" },
            ] as const
          ).map((s) => (
            <button
              key={s.id}
              type="button"
              onClick={() => setSortBy(s.id)}
              className={`rounded-full px-2.5 py-1 font-semibold transition ${
                sortBy === s.id
                  ? "bg-[#141416] text-white"
                  : "aegis-subtle-surface aegis-text-secondary"
              }`}
            >
              {s.label}
            </button>
          ))}
        </div>
      </div>

      <div className="aegis-card overflow-hidden rounded-[24px]">
        <div className="aegis-scroll max-h-[480px] overflow-x-auto overflow-y-auto">
          <table className="w-full min-w-[720px] text-left text-xs">
            <thead className="sticky top-0 z-10 border-b border-zinc-500/15 bg-zinc-500/10 backdrop-blur-md">
              <tr className="aegis-text-muted text-[10px] font-bold tracking-wider uppercase">
                <th className="px-4 py-3">Aplikasi / Penjelasan Awam</th>
                <th className="px-3 py-3 text-right">CPU</th>
                <th className="px-3 py-3 text-right">RAM</th>
                <th className="px-3 py-3 text-right">Disk I/O</th>
                <th className="px-3 py-3 text-right">Net</th>
                <th className="px-4 py-3 text-right">Aksi Aman</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-zinc-500/10">
              {filtered.slice(0, 120).map((proc) => {
                const diskTotal = proc.diskReadKbps + proc.diskWriteKbps;
                return (
                  <tr
                    key={`${proc.pid}-${proc.name}`}
                    className="transition hover:bg-zinc-500/6"
                  >
                    <td className="max-w-[330px] px-4 py-2.5">
                      <div className="flex items-center gap-2">
                        <span className="aegis-text-primary truncate font-semibold">
                          {proc.friendlyName}
                        </span>
                        <span className="aegis-text-muted font-mono text-[10px]">
                          {proc.name} #{proc.pid}
                        </span>
                        {proc.isProtected && (
                          <span
                            title="Dilindungi oleh Protected System Denylist"
                            className="inline-flex items-center gap-1 rounded-full border border-zinc-500/25 bg-zinc-500/10 px-2 py-0.5 text-[9px] font-bold text-zinc-500"
                          >
                            <Lock className="h-2.5 w-2.5" />
                            Protected
                          </span>
                        )}
                      </div>
                      <p className="aegis-text-muted mt-0.5 truncate text-[11px]">
                        {proc.plainDescription}
                      </p>
                    </td>

                    <td className="aegis-text-primary px-3 py-2.5 text-right font-semibold tabular-nums">
                      {proc.cpuPercent.toFixed(1)}%
                    </td>
                    <td className="aegis-text-primary px-3 py-2.5 text-right font-bold tabular-nums">
                      {proc.memoryMb >= 1024
                        ? `${(proc.memoryMb / 1024).toFixed(2)} GB`
                        : `${proc.memoryMb.toFixed(0)} MB`}
                    </td>
                    <td className="aegis-text-secondary px-3 py-2.5 text-right tabular-nums">
                      {diskTotal > 0 ? `${diskTotal.toFixed(0)} KB/s` : "—"}
                    </td>
                    <td className="aegis-text-secondary px-3 py-2.5 text-right tabular-nums">
                      {proc.activeConnections > 0 ? `${proc.activeConnections} kon.` : "—"}
                    </td>

                    <td className="px-4 py-2.5">
                      <div className="flex items-center justify-end gap-1.5">
                        <button
                          type="button"
                          onClick={() => onOpenLocation(proc.pid)}
                          title="Buka Lokasi File di Windows Explorer"
                          className="aegis-subtle-surface aegis-text-secondary inline-flex h-7 w-7 items-center justify-center rounded-full transition hover:opacity-80"
                        >
                          <FolderOpen className="h-3.5 w-3.5" />
                        </button>

                        {!proc.isProtected && (
                          <button
                            type="button"
                            onClick={() =>
                              onAnalyzeWithAI({
                                sourceTab: "processes",
                                title: `Audit Proses Berat: ${proc.friendlyName} (${proc.name})`,
                                summary: `Proses ${proc.name} (PID ${proc.pid}) memakai ${proc.memoryMb.toFixed(0)} MB RAM, ${proc.cpuPercent.toFixed(1)}% CPU, dan ${proc.activeConnections} koneksi aktif.`,
                                targetProcessName: proc.name,
                                targetPid: proc.pid,
                                targetMemoryMb: proc.memoryMb,
                              })
                            }
                            title="Analisis dengan Aegis AI"
                            className="aegis-subtle-surface aegis-text-primary inline-flex h-7 items-center gap-1 rounded-full px-2.5 text-[10px] font-semibold transition hover:bg-[#141416] hover:text-white"
                          >
                            <Sparkles className="h-3 w-3" />
                            AI
                          </button>
                        )}

                        <button
                          type="button"
                          disabled={proc.isProtected}
                          onClick={() => setConfirmKill(proc)}
                          title={
                            proc.isProtected
                              ? "Proses vital Windows tidak dapat dihentikan"
                              : "Hentikan Proses (End Task)"
                          }
                          className="inline-flex h-7 w-7 items-center justify-center rounded-full border border-rose-500/25 bg-rose-500/10 text-rose-500 transition hover:bg-rose-500 hover:text-white disabled:cursor-not-allowed disabled:opacity-30"
                        >
                          <OctagonX className="h-3.5 w-3.5" />
                        </button>
                      </div>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      </div>

      {/* Explicit End Task Confirmation Modal */}
      {confirmKill && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/30 p-4 backdrop-blur-sm"
          onClick={() => setConfirmKill(null)}
        >
          <div
            className="aegis-sticky-glass w-full max-w-md rounded-[24px] p-5"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-start gap-3">
              <div className="flex h-10 w-10 shrink-0 items-center justify-center rounded-2xl bg-rose-500/15 text-rose-500">
                <ShieldAlert className="h-5 w-5" />
              </div>
              <div>
                <h3 className="aegis-text-primary text-sm font-bold">
                  Konfirmasi End Task: {confirmKill.friendlyName}
                </h3>
                <p className="aegis-text-secondary mt-1 text-xs leading-relaxed">
                  Anda akan menghentikan proses <strong>{confirmKill.name}</strong> (PID{" "}
                  <span className="tabular-nums">{confirmKill.pid}</span>) yang memakai{" "}
                  <strong>{confirmKill.memoryMb.toFixed(0)} MB RAM</strong>. Data yang belum
                  disimpan di aplikasi tersebut dapat hilang.
                </p>
              </div>
            </div>

            <div className="mt-4 flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setConfirmKill(null)}
                className="aegis-subtle-surface aegis-text-primary rounded-full px-4 py-1.5 text-xs font-semibold"
              >
                Batal
              </button>
              <button
                type="button"
                onClick={() => {
                  const target = confirmKill;
                  setConfirmKill(null);
                  onTerminateProcess(target.pid, target.name);
                }}
                className="rounded-full bg-rose-600 px-4 py-1.5 text-xs font-semibold text-white transition hover:bg-rose-700"
              >
                Ya, Hentikan Proses
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
