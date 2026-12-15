import {
  FlaskConical,
  Layers,
  Moon,
  Shield,
  ShieldCheck,
  SlidersHorizontal,
  Sun,
  WifiOff,
} from "lucide-react";
import type {
  AppearanceSettings,
  DaemonSettings,
  GlassTheme,
  PrivilegeStatus,
  SimulationScenarioId,
  SurfaceContrast,
  WindowMaterial,
} from "../types/agent";

interface SettingsViewProps {
  appearance: AppearanceSettings;
  daemonSettings: DaemonSettings;
  privilege: PrivilegeStatus;
  simulationMode: boolean;
  offlineMode: boolean;
  onChangeAppearance: (next: Partial<AppearanceSettings>) => void;
  onChangeDaemonSettings: (next: Partial<DaemonSettings>) => void;
  onRestartAsAdmin: () => void;
  onToggleSimulation: (enabled: boolean) => void;
  onTriggerScenario: (scenarioId: SimulationScenarioId) => void;
  onToggleOffline: (offline: boolean) => void;
}

const CONTRAST_OPTIONS: Array<{ id: SurfaceContrast; label: string }> = [
  { id: "soft", label: "Soft" },
  { id: "balanced", label: "Balanced" },
  { id: "high", label: "High" },
];

const THEME_OPTIONS: Array<{ id: GlassTheme; label: string; icon: typeof Sun }> = [
  { id: "light", label: "Light Frost", icon: Sun },
  { id: "dark", label: "Dark Smoked", icon: Moon },
];

const SCENARIOS: Array<{ id: SimulationScenarioId; label: string }> = [
  { id: "app_crash_0xc0000005", label: "App Crash 0xc0000005" },
  { id: "ram_bottleneck_bloat", label: "RAM Bottleneck 89%" },
  { id: "outdated_driver_winget", label: "Driver & Winget" },
];

export function SettingsView({
  appearance,
  daemonSettings,
  privilege,
  simulationMode,
  offlineMode,
  onChangeAppearance,
  onChangeDaemonSettings,
  onRestartAsAdmin,
  onToggleSimulation,
  onTriggerScenario,
  onToggleOffline,
}: SettingsViewProps) {
  const materialOptions: Array<{ id: WindowMaterial; label: string; desc: string }> = [
    { id: "acrylic", label: "Acrylic", desc: "Apple Deep Frost" },
    {
      id: "mica",
      label: "Mica / Soft Blur",
      desc: privilege.supportsNativeMica
        ? "Native Windows 11 Mica"
        : "Mode Blur Halus di Windows 10",
    },
    { id: "solid", label: "Solid", desc: "Opaque Minimal" },
  ];

  return (
    <div className="mx-auto flex max-w-3xl flex-col gap-5 pb-6">
      <div>
        <h2 className="aegis-glass-heading text-lg font-semibold tracking-tight">Settings</h2>
        <p className="aegis-glass-label text-xs">
          Kustomisasi efek kaca, hak akses sistem, ambang batas daemon, dan pengujian juri.
        </p>
      </div>

      {/* 1. Appearance & Glassmorphism */}
      <section className="aegis-card space-y-4 rounded-[24px] p-5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2.5">
            <Layers className="aegis-text-primary h-4 w-4" />
            <h3 className="aegis-text-primary text-sm font-semibold">
              Appearance &amp; Glassmorphism
            </h3>
          </div>

          <div className="aegis-subtle-surface inline-flex rounded-full p-1">
            {THEME_OPTIONS.map((opt) => {
              const Icon = opt.icon;
              const active = appearance.glassTheme === opt.id;
              return (
                <button
                  key={opt.id}
                  type="button"
                  onClick={() => onChangeAppearance({ glassTheme: opt.id })}
                  className={`inline-flex items-center gap-1.5 rounded-full px-3 py-1 text-[11px] font-semibold transition ${
                    active ? "bg-[#141416] text-white" : "aegis-text-secondary"
                  }`}
                >
                  <Icon className="h-3 w-3" />
                  {opt.label}
                </button>
              );
            })}
          </div>
        </div>

        {/* Live Glass Preview Strip */}
        <div
          className="relative overflow-hidden rounded-2xl border border-zinc-500/20 p-3.5"
          style={{
            background:
              appearance.glassTheme === "dark"
                ? "linear-gradient(125deg, #1e293b 0%, #0f172a 48%, #312e81 100%)"
                : "linear-gradient(125deg, #bfdbfe 0%, #e0e7ff 50%, #fbcfe8 100%)",
          }}
        >
          <div className="aegis-card flex flex-wrap items-center justify-between gap-3 rounded-xl px-4 py-2.5">
            <div>
              <p className="aegis-text-primary text-xs font-semibold">Live Glass Preview</p>
              <p className="aegis-text-muted text-[11px]">
                Material: {appearance.material} · Opacity {appearance.opacity}% · Contrast{" "}
                {appearance.contrast}
              </p>
            </div>
            <span className="rounded-full bg-[#141416] px-3 py-1 text-[10px] font-semibold text-white tabular-nums">
              {appearance.glassTheme === "dark" ? "Dark Glass" : "Light Frost"}
            </span>
          </div>
        </div>

        <div className="grid gap-2.5 sm:grid-cols-3">
          {materialOptions.map((opt) => {
            const active = appearance.material === opt.id;
            return (
              <button
                key={opt.id}
                type="button"
                onClick={() => onChangeAppearance({ material: opt.id })}
                className={`rounded-2xl border px-3.5 py-2.5 text-left transition-all duration-200 ${
                  active
                    ? "border-[#141416] bg-[#141416] text-white shadow-sm"
                    : "aegis-subtle-surface aegis-text-primary hover:opacity-90"
                }`}
              >
                <p className="text-xs font-semibold">{opt.label}</p>
                <p className={`text-[11px] ${active ? "text-zinc-300" : "aegis-text-muted"}`}>
                  {opt.desc}
                </p>
              </button>
            );
          })}
        </div>

        <div className="grid gap-4 pt-1 sm:grid-cols-2">
          <div className="aegis-subtle-surface rounded-2xl p-3.5">
            <div className="mb-2 flex items-center justify-between text-xs">
              <span className="aegis-text-primary font-medium">Glass Opacity</span>
              <span className="aegis-text-primary font-semibold tabular-nums">
                {appearance.opacity}%
              </span>
            </div>
            <input
              type="range"
              min={15}
              max={95}
              value={appearance.opacity}
              onChange={(e) => onChangeAppearance({ opacity: Number(e.target.value) })}
              className="h-1.5 w-full cursor-pointer accent-[#141416]"
              aria-label="Glass Opacity"
            />
            <div className="aegis-text-muted mt-1 flex justify-between text-[10px] tabular-nums">
              <span>15% Bening</span>
              <span>95% Pekat</span>
            </div>
          </div>

          <div className="aegis-subtle-surface rounded-2xl p-3.5">
            <p className="aegis-text-primary mb-2 text-xs font-medium">Surface Contrast</p>
            <div className="grid grid-cols-3 gap-1 rounded-xl bg-zinc-500/10 p-1">
              {CONTRAST_OPTIONS.map((opt) => {
                const active = appearance.contrast === opt.id;
                return (
                  <button
                    key={opt.id}
                    type="button"
                    onClick={() => onChangeAppearance({ contrast: opt.id })}
                    className={`rounded-lg py-1 text-[11px] font-semibold transition ${
                      active
                        ? "bg-[#141416] text-white shadow-xs"
                        : "aegis-text-secondary"
                    }`}
                  >
                    {opt.label}
                  </button>
                );
              })}
            </div>
          </div>
        </div>

        <div className="aegis-subtle-surface flex items-center justify-between gap-3 rounded-2xl px-4 py-3">
          <div>
            <p className="aegis-text-primary text-xs font-semibold">
              Reduce Motion / Ultra Low-RAM Blur
            </p>
            <p className="aegis-text-muted text-[11px]">
              Matikan animasi transisi &amp; blur CSS tambahan untuk perangkat spek minimal.
            </p>
          </div>
          <button
            type="button"
            onClick={() => onChangeAppearance({ reduceMotion: !appearance.reduceMotion })}
            className={`shrink-0 rounded-full px-3.5 py-1 text-[11px] font-semibold transition ${
              appearance.reduceMotion
                ? "bg-[#141416] text-white"
                : "aegis-subtle-surface aegis-text-secondary"
            }`}
          >
            {appearance.reduceMotion ? "Aktif" : "Mati"}
          </button>
        </div>
      </section>

      {/* 2. System Access & Privileges */}
      <section className="aegis-card space-y-3.5 rounded-[24px] p-5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-2.5">
            {privilege.isAdmin ? (
              <ShieldCheck className="h-4 w-4 text-emerald-600" />
            ) : (
              <Shield className="aegis-text-primary h-4 w-4" />
            )}
            <div>
              <h3 className="aegis-text-primary text-sm font-semibold">
                System Access &amp; Privileges
              </h3>
              <p className="aegis-text-muted text-[11px]">
                {privilege.osVersion} · Perangkat {privilege.computerNameMasked}
              </p>
            </div>
          </div>

          <span
            className={`rounded-full border px-3 py-1 text-[11px] font-semibold ${
              privilege.isAdmin
                ? "border-emerald-500/30 bg-emerald-500/12 text-emerald-600"
                : "aegis-subtle-surface aegis-text-primary"
            }`}
          >
            {privilege.isAdmin ? "Administrator Mode" : "Standard Mode"}
          </span>
        </div>

        <div className="aegis-subtle-surface flex flex-wrap items-center justify-between gap-3 rounded-2xl px-4 py-3">
          <p className="aegis-text-secondary max-w-md text-xs leading-relaxed">
            {privilege.isAdmin
              ? "Akses penuh aktif: mendukung pembacaan path proses sistem, HKLM, dan pembuatan Windows System Restore Point."
              : "Mode Standar sudah cukup untuk pemantauan, hapus cache aman, dan startup user. Jalankan sebagai Administrator bila perlu membuat System Restore Point."}
          </p>

          {!privilege.isAdmin && (
            <button
              type="button"
              onClick={onRestartAsAdmin}
              className="rounded-full bg-[#141416] px-4 py-2 text-xs font-semibold text-white transition hover:bg-zinc-800"
            >
              Restart as Administrator
            </button>
          )}
        </div>
      </section>

      {/* 3. Daemon & Proactive Guardrails */}
      <section className="aegis-card space-y-4 rounded-[24px] p-5">
        <div className="flex items-center gap-2.5">
          <SlidersHorizontal className="aegis-text-primary h-4 w-4" />
          <h3 className="aegis-text-primary text-sm font-semibold">
            Daemon &amp; Proactive Thresholds
          </h3>
        </div>

        <div className="grid gap-3 sm:grid-cols-3">
          <div className="aegis-subtle-surface rounded-2xl p-3.5">
            <div className="mb-2 flex items-center justify-between text-xs">
              <span className="aegis-text-secondary font-medium">RAM Alert</span>
              <span className="aegis-text-primary font-semibold tabular-nums">
                {daemonSettings.ramThresholdPercent}%
              </span>
            </div>
            <input
              type="range"
              min={65}
              max={95}
              value={daemonSettings.ramThresholdPercent}
              onChange={(e) =>
                onChangeDaemonSettings({ ramThresholdPercent: Number(e.target.value) })
              }
              className="h-1.5 w-full cursor-pointer accent-[#141416]"
              aria-label="RAM Alert Threshold"
            />
          </div>

          <div className="aegis-subtle-surface rounded-2xl p-3.5">
            <div className="mb-2 flex items-center justify-between text-xs">
              <span className="aegis-text-secondary font-medium">Disk C: Low</span>
              <span className="aegis-text-primary font-semibold tabular-nums">
                {daemonSettings.diskThresholdGb} GB
              </span>
            </div>
            <input
              type="range"
              min={5}
              max={40}
              value={daemonSettings.diskThresholdGb}
              onChange={(e) =>
                onChangeDaemonSettings({ diskThresholdGb: Number(e.target.value) })
              }
              className="h-1.5 w-full cursor-pointer accent-[#141416]"
              aria-label="Disk Low Threshold"
            />
          </div>

          <div className="aegis-subtle-surface rounded-2xl p-3.5">
            <p className="aegis-text-secondary mb-2 text-xs font-medium">Polling Interval</p>
            <div className="grid grid-cols-2 gap-1 rounded-xl bg-zinc-500/10 p-1">
              {([2, 5] as const).map((sec) => (
                <button
                  key={sec}
                  type="button"
                  onClick={() => onChangeDaemonSettings({ pollIntervalSecs: sec })}
                  className={`rounded-lg py-1 text-[11px] font-semibold tabular-nums transition ${
                    daemonSettings.pollIntervalSecs === sec
                      ? "bg-[#141416] text-white shadow-xs"
                      : "aegis-text-secondary"
                  }`}
                >
                  {sec} detik
                </button>
              ))}
            </div>
          </div>
        </div>

        <p className="aegis-text-muted text-[11px]">
          Proteksi aktif: Auto-Snapshot sebelum eksekusi, Protected Process Denylist, dan masking
          path pengguna (<code>C:\Users\&lt;USER&gt;\...</code>).
        </p>
      </section>

      {/* 4. Demo & Testing */}
      <section className="aegis-card space-y-3.5 rounded-[24px] p-5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-2.5">
            <FlaskConical className="aegis-text-primary h-4 w-4" />
            <div>
              <h3 className="aegis-text-primary text-sm font-semibold">
                Demo &amp; Testing (Judge Simulation Mode)
              </h3>
              <p className="aegis-text-muted text-[11px]">
                Saat OFF, dashboard membaca metrik Windows nyata 1:1 dengan Task Manager.
              </p>
            </div>
          </div>

          <button
            type="button"
            onClick={() => onToggleSimulation(!simulationMode)}
            className={`rounded-full px-4 py-1.5 text-xs font-semibold transition ${
              simulationMode
                ? "bg-[#141416] text-white"
                : "aegis-subtle-surface aegis-text-primary"
            }`}
          >
            {simulationMode ? "Simulation ON" : "Real Telemetry"}
          </button>
        </div>

        <div className="flex flex-wrap gap-2">
          {SCENARIOS.map((sc) => (
            <button
              key={sc.id}
              type="button"
              onClick={() => onTriggerScenario(sc.id)}
              className="aegis-subtle-surface aegis-text-primary rounded-full px-3.5 py-1.5 text-xs font-medium transition hover:opacity-80"
            >
              Uji: {sc.label}
            </button>
          ))}
        </div>

        <div className="aegis-subtle-surface flex items-center justify-between rounded-2xl px-4 py-2.5">
          <div className="aegis-text-primary flex items-center gap-2 text-xs font-medium">
            <WifiOff className="aegis-text-muted h-3.5 w-3.5" />
            Simulate Offline Mode (Graceful Degradation)
          </div>
          <button
            type="button"
            onClick={() => onToggleOffline(!offlineMode)}
            className={`rounded-full px-3 py-1 text-[11px] font-semibold transition ${
              offlineMode
                ? "border border-amber-500/35 bg-amber-500/15 text-amber-600"
                : "aegis-subtle-surface aegis-text-secondary"
            }`}
          >
            {offlineMode ? "Offline ON" : "Online"}
          </button>
        </div>
      </section>
    </div>
  );
}
