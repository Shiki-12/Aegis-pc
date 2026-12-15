import { ShieldAlert, Sparkles } from "lucide-react";

export function ActionPlanConsole() {
  return (
    <section className="space-y-4">
      <div className="rounded-xl border border-slate-800 bg-slate-900/70 p-5">
        <div className="flex items-center gap-3">
          <Sparkles className="h-5 w-5 text-sky-400" />
          <div>
            <h2 className="text-base font-semibold text-slate-100">Action Plan Console</h2>
            <p className="text-xs text-slate-400">
              Placeholder view — Gemini API structured remediation plans &amp; approval_token gate
            </p>
          </div>
        </div>
      </div>

      <div className="rounded-xl border border-dashed border-slate-700 bg-slate-900/30 p-6 text-center">
        <ShieldAlert className="mx-auto h-6 w-6 text-slate-500" />
        <p className="mt-2 text-sm text-slate-400">
          No pending remediation plan. Tier-2 mutating tools require explicit user approval.
        </p>
      </div>
    </section>
  );
}
