import { useI18n } from "../../i18n/I18nContext";

interface HygieneRingsChartProps {
  startupScore: number;
  cacheScore: number;
  healthScore: number;
}

export function HygieneRingsChart({
  startupScore,
  cacheScore,
  healthScore,
}: HygieneRingsChartProps) {
  const { t } = useI18n();
  const rings = [
    { label: t.dashboard.hygieneStartup, score: startupScore, radius: 44, stroke: "var(--chart-stroke)" },
    { label: t.dashboard.hygieneCache, score: cacheScore, radius: 33, stroke: "var(--chart-secondary)" },
    { label: t.dashboard.hygieneHealth, score: healthScore, radius: 22, stroke: "#94A3B8" },
  ];

  const overall = Math.round((startupScore + cacheScore + healthScore) / 3);

  return (
    <div className="flex flex-col items-center gap-3.5 @[260px]:flex-row @[260px]:items-center @[260px]:gap-4">
      <div className="relative flex h-24 w-24 shrink-0 items-center justify-center @[280px]:h-26 @[280px]:w-26">
        <svg
          viewBox="0 0 112 112"
          className="h-full w-full -rotate-90"
          aria-label={t.dashboard.hygieneRingsAria}
        >
          {rings.map((ring) => {
            const circumference = 2 * Math.PI * ring.radius;
            const offset =
              circumference * (1 - Math.max(0, Math.min(100, ring.score)) / 100);
            return (
              <g key={ring.label}>
                <circle
                  cx="56"
                  cy="56"
                  r={ring.radius}
                  fill="none"
                  stroke="var(--subtle-bg)"
                  strokeWidth="6.5"
                />
                <circle
                  cx="56"
                  cy="56"
                  r={ring.radius}
                  fill="none"
                  stroke={ring.stroke}
                  strokeWidth="6.5"
                  strokeLinecap="round"
                  strokeDasharray={circumference}
                  strokeDashoffset={offset}
                  className="transition-all duration-500"
                />
              </g>
            );
          })}
        </svg>
        <div className="absolute inset-0 flex flex-col items-center justify-center">
          <span className="aegis-text-primary text-base font-bold tracking-tight tabular-nums">
            {overall}%
          </span>
        </div>
      </div>

      <div className="grid w-full grid-cols-3 gap-2 text-xs @[260px]:grid-cols-1 @[260px]:gap-2">
        {rings.map((ring) => (
          <div
            key={ring.label}
            className="flex flex-col items-center justify-between gap-0.5 @[260px]:flex-row @[260px]:gap-2"
          >
            <span className="aegis-text-secondary inline-flex items-center gap-1.5 truncate text-[11px]">
              <span
                className="h-2 w-2 shrink-0 rounded-full"
                style={{ backgroundColor: ring.stroke }}
              />
              {ring.label}
            </span>
            <span className="aegis-text-primary font-semibold tabular-nums">
              {ring.score}%
            </span>
          </div>
        ))}
      </div>
    </div>
  );
}
