import { useEffect } from "react";
import { Gauge, ShieldCheck, Thermometer, Wifi } from "lucide-react";

interface AdminOnboardingModalProps {
  open: boolean;
  onAcceptAdmin: () => void;
  onContinueStandard: () => void;
}

export function AdminOnboardingModal({
  open,
  onAcceptAdmin,
  onContinueStandard,
}: AdminOnboardingModalProps) {
  useEffect(() => {
    if (!open) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onContinueStandard();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onContinueStandard, open]);

  if (!open) return null;

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/35 p-4 backdrop-blur-sm"
      role="dialog"
      aria-modal="true"
      aria-labelledby="admin-onboarding-title"
    >
      <div className="aegis-sticky-glass w-full max-w-md rounded-[26px] p-6">
        <div className="flex h-11 w-11 items-center justify-center rounded-2xl bg-[#141416] text-white shadow-sm">
          <ShieldCheck className="h-5.5 w-5.5" />
        </div>

        <h2
          id="admin-onboarding-title"
          className="aegis-text-primary mt-4 text-lg font-bold tracking-tight"
        >
          Buka Kemampuan Penuh AegisPC
        </h2>
        <p className="aegis-text-secondary mt-1.5 text-xs leading-relaxed">
          Mode Administrator mengaktifkan pembacaan suhu hardware (CPU/SSD), kecepatan internet
          presisi per aplikasi (Mbps), serta pembuatan Windows Restore Point.
        </p>

        <ul className="mt-4 space-y-2">
          <li className="aegis-subtle-surface flex items-center gap-2.5 rounded-2xl px-3.5 py-2.5 text-xs">
            <Thermometer className="aegis-text-primary h-4 w-4 shrink-0" />
            <span className="aegis-text-primary font-medium">Sensor Suhu Hardware</span>
          </li>
          <li className="aegis-subtle-surface flex items-center gap-2.5 rounded-2xl px-3.5 py-2.5 text-xs">
            <Wifi className="aegis-text-primary h-4 w-4 shrink-0" />
            <span className="aegis-text-primary font-medium">Mbps Presisi per Aplikasi</span>
          </li>
          <li className="aegis-subtle-surface flex items-center gap-2.5 rounded-2xl px-3.5 py-2.5 text-xs">
            <Gauge className="aegis-text-primary h-4 w-4 shrink-0" />
            <span className="aegis-text-primary font-medium">
              Auto-Start Admin &amp; Restore Point
            </span>
          </li>
        </ul>

        <div className="mt-5 flex flex-col gap-2 sm:flex-row-reverse">
          <button
            type="button"
            onClick={onAcceptAdmin}
            className="flex-1 rounded-full bg-[#141416] px-4 py-2.5 text-xs font-semibold text-white transition hover:bg-zinc-800"
          >
            Jalankan sebagai Administrator
          </button>
          <button
            type="button"
            onClick={onContinueStandard}
            className="aegis-subtle-surface aegis-text-primary rounded-full px-4 py-2.5 text-xs font-semibold transition hover:opacity-80"
          >
            Lanjut Mode Standar
          </button>
        </div>
      </div>
    </div>
  );
}
