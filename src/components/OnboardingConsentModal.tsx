import { useState } from "react";
import { Check, Lock, ShieldCheck, X } from "lucide-react";

interface OnboardingConsentModalProps {
  open: boolean;
  viewOnly?: boolean;
  onAccept?: (opts: { defaultAdmin: boolean; autoStart: boolean }) => void;
  onClose?: () => void;
}

export function OnboardingConsentModal({
  open,
  viewOnly = false,
  onAccept,
  onClose,
}: OnboardingConsentModalProps) {
  const [tosChecked, setTosChecked] = useState(viewOnly);
  const [defaultAdmin, setDefaultAdmin] = useState(true);
  const [autoStart, setAutoStart] = useState(true);
  const [activeDocTab, setActiveDocTab] = useState<"privacy" | "tos">("privacy");

  if (!open) return null;

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/40 p-4 backdrop-blur-sm"
      role="dialog"
      aria-modal="true"
      aria-labelledby="onboarding-title"
    >
      <div className="aegis-sticky-glass flex max-h-[90vh] w-full max-w-lg flex-col overflow-hidden rounded-[26px] p-6">
        <div className="flex items-start justify-between gap-3">
          <div className="flex items-center gap-3">
            <div className="flex h-11 w-11 shrink-0 items-center justify-center rounded-2xl bg-[#141416] text-white shadow-sm">
              <ShieldCheck className="h-5.5 w-5.5" />
            </div>
            <div>
              <h2
                id="onboarding-title"
                className="aegis-text-primary text-lg font-bold tracking-tight"
              >
                {viewOnly ? "Terms of Service & Privacy Policy" : "Selamat Datang di AegisPC"}
              </h2>
              <p className="aegis-text-muted text-xs">
                {viewOnly
                  ? "Versi 1.0 — Ringkasan privasi lokal & ketentuan penggunaan"
                  : "Satu langkah singkat sebelum mulai memantau & mengoptimalkan PC Anda."}
              </p>
            </div>
          </div>

          {viewOnly && onClose && (
            <button
              type="button"
              onClick={onClose}
              aria-label="Tutup"
              className="aegis-subtle-surface aegis-text-secondary inline-flex h-8 w-8 items-center justify-center rounded-full"
            >
              <X className="h-4 w-4" />
            </button>
          )}
        </div>

        {/* Privacy / TOS Tabs */}
        <div className="aegis-subtle-surface mt-4 grid grid-cols-2 gap-1 rounded-full p-1 text-xs font-semibold">
          <button
            type="button"
            onClick={() => setActiveDocTab("privacy")}
            className={`rounded-full py-1.5 transition ${
              activeDocTab === "privacy"
                ? "bg-[#141416] text-white"
                : "aegis-text-secondary"
            }`}
          >
            Privasi &amp; Keamanan Data
          </button>
          <button
            type="button"
            onClick={() => setActiveDocTab("tos")}
            className={`rounded-full py-1.5 transition ${
              activeDocTab === "tos"
                ? "bg-[#141416] text-white"
                : "aegis-text-secondary"
            }`}
          >
            Ketentuan Penggunaan (TOS)
          </button>
        </div>

        <div className="aegis-subtle-surface aegis-scroll mt-3 max-h-40 overflow-y-auto rounded-2xl p-4 text-xs leading-relaxed aegis-text-secondary">
          {activeDocTab === "privacy" ? (
            <ul className="space-y-2">
              <li className="flex items-start gap-2">
                <Lock className="mt-0.5 h-3.5 w-3.5 shrink-0 aegis-text-primary" />
                <span>
                  100% pemantauan performa (CPU, RAM, Disk, Jaringan, Suhu) berjalan{" "}
                  <strong>lokal di PC Anda</strong>.
                </span>
              </li>
              <li className="flex items-start gap-2">
                <Check className="mt-0.5 h-3.5 w-3.5 shrink-0 aegis-text-primary" />
                <span>
                  AegisPC <strong>tidak pernah membaca</strong> dokumen, foto, kata sandi, atau
                  riwayat browser Anda.
                </span>
              </li>
              <li className="flex items-start gap-2">
                <Check className="mt-0.5 h-3.5 w-3.5 shrink-0 aegis-text-primary" />
                <span>
                  <em>Username</em> Windows disamarkan (<code>C:\Users\&lt;USER&gt;\...</code>)
                  sebelum analisis; <em>Protected Denylist</em> mencegah penghentian proses inti
                  Windows.
                </span>
              </li>
              <li className="flex items-start gap-2">
                <Check className="mt-0.5 h-3.5 w-3.5 shrink-0 aegis-text-primary" />
                <span>
                  Tidak ada perubahan sistem tanpa persetujuan eksplisit (Human-in-the-Loop).
                </span>
              </li>
            </ul>
          ) : (
            <ul className="space-y-2">
              <li>
                • Aplikasi disediakan sebagai alat bantu pemantauan &amp; pemeliharaan mandiri (
                <strong>&ldquo;as-is&rdquo;</strong>, lisensi MIT).
              </li>
              <li>
                • Fitur akses jaringan lokal/tunnel (<strong>Remote Monitor</strong>) nonaktif
                secara default dan selalu dilindungi 6-digit PIN / cookie sesi sementara.
              </li>
              <li>
                • Pengguna memegang kendali penuh dan dapat menonaktifkan <em>Auto-Start</em>,
                mode Administrator, atau melakukan <em>Rollback</em> kapan saja melalui Settings.
              </li>
            </ul>
          )}
        </div>

        {!viewOnly && (
          <div className="mt-4 space-y-2.5 text-xs">
            <label className="flex cursor-pointer items-start gap-2.5">
              <input
                type="checkbox"
                checked={tosChecked}
                onChange={(e) => setTosChecked(e.target.checked)}
                className="mt-0.5 h-4 w-4 accent-[#141416]"
              />
              <span className="aegis-text-primary font-semibold">
                Saya telah membaca dan menyetujui Terms of Service serta Privacy Policy AegisPC.
              </span>
            </label>

            <label className="aegis-subtle-surface flex cursor-pointer items-start gap-2.5 rounded-2xl px-3.5 py-2.5">
              <input
                type="checkbox"
                checked={defaultAdmin}
                onChange={(e) => setDefaultAdmin(e.target.checked)}
                className="mt-0.5 h-4 w-4 accent-[#141416]"
              />
              <div>
                <p className="aegis-text-primary font-semibold">
                  Jalankan Mode Administrator sebagai default
                </p>
                <p className="aegis-text-muted text-[11px]">
                  Sensor suhu hardware, Mbps presisi EStats, &amp; Restore Point (otomatis
                  fallback ke Mode Standar bila UAC dibatalkan).
                </p>
              </div>
            </label>

            <label className="aegis-subtle-surface flex cursor-pointer items-start gap-2.5 rounded-2xl px-3.5 py-2.5">
              <input
                type="checkbox"
                checked={autoStart}
                onChange={(e) => setAutoStart(e.target.checked)}
                className="mt-0.5 h-4 w-4 accent-[#141416]"
              />
              <div>
                <p className="aegis-text-primary font-semibold">
                  Aktifkan Auto-Start saat Windows menyala
                </p>
                <p className="aegis-text-muted text-[11px]">
                  Langsung berjalan senyap di System Tray &amp; tampil di tab Startup Task Manager.
                </p>
              </div>
            </label>
          </div>
        )}

        <div className="mt-5 flex justify-end gap-2">
          {viewOnly ? (
            <button
              type="button"
              onClick={onClose}
              className="rounded-full bg-[#141416] px-5 py-2 text-xs font-semibold text-white hover:bg-zinc-800"
            >
              Tutup
            </button>
          ) : (
            <button
              type="button"
              disabled={!tosChecked}
              onClick={() => onAccept?.({ defaultAdmin, autoStart })}
              className="w-full rounded-full bg-[#141416] px-5 py-2.5 text-xs font-semibold text-white transition hover:bg-zinc-800 disabled:cursor-not-allowed disabled:opacity-40"
            >
              Setuju &amp; Lanjutkan
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
