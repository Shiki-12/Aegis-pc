import { useState } from "react";
import type { MouseEvent } from "react";
import { useI18n } from "../../i18n/I18nContext";
import type { TelemetryPoint } from "../../types/agent";

interface TelemetrySplineChartProps {
  points: TelemetryPoint[];
}

function toSmoothPath(coords: Array<{ x: number; y: number }>): string {
  if (coords.length === 0) return "";
  if (coords.length === 1) return `M ${coords[0].x.toFixed(1)} ${coords[0].y.toFixed(1)}`;

  let path = `M ${coords[0].x.toFixed(1)} ${coords[0].y.toFixed(1)}`;
  for (let i = 0; i < coords.length - 1; i++) {
    const p0 = coords[Math.max(i - 1, 0)];
    const p1 = coords[i];
    const p2 = coords[i + 1];
    const p3 = coords[Math.min(i + 2, coords.length - 1)];

    const cp1x = p1.x + (p2.x - p0.x) / 6;
    const cp1y = p1.y + (p2.y - p0.y) / 6;
    const cp2x = p2.x - (p3.x - p1.x) / 6;
    const cp2y = p2.y - (p3.y - p1.y) / 6;

    path += ` C ${cp1x.toFixed(1)} ${cp1y.toFixed(1)}, ${cp2x.toFixed(1)} ${cp2y.toFixed(1)}, ${p2.x.toFixed(1)} ${p2.y.toFixed(1)}`;
  }
  return path;
}

export function TelemetrySplineChart({ points }: TelemetrySplineChartProps) {
  const { t } = useI18n();
  const [hoverIdx, setHoverIdx] = useState<number | null>(null);

  const width = 420;
  const height = 132;
  const padLeft = 30;
  const padRight = 8;
  const padY = 12;
  const plotW = width - padLeft - padRight;
  const plotH = height - padY * 2;

  const allValues = points.flatMap((p) => [p.ramPercent, p.cpuPercent]);
  const rawMin = allValues.length > 0 ? Math.min(...allValues) : 0;
  const rawMax = allValues.length > 0 ? Math.max(...allValues) : 100;

  let domainMin = Math.max(0, Math.floor((rawMin - 8) / 10) * 10);
  let domainMax = Math.min(100, Math.ceil((rawMax + 8) / 10) * 10);
  if (domainMax - domainMin < 24) {
    const center = (domainMin + domainMax) / 2;
    domainMin = Math.max(0, Math.floor((center - 15) / 5) * 5);
    domainMax = Math.min(100, domainMin + 30);
  }
  const span = Math.max(1, domainMax - domainMin);

  const mapCoords = (getter: (pt: TelemetryPoint) => number) =>
    points.map((pt, idx) => {
      const x = padLeft + (idx / Math.max(points.length - 1, 1)) * plotW;
      const clamped = Math.max(domainMin, Math.min(domainMax, getter(pt)));
      const y = padY + (1 - (clamped - domainMin) / span) * plotH;
      return { x, y };
    });

  const ramCoords = mapCoords((p) => p.ramPercent);
  const cpuCoords = mapCoords((p) => p.cpuPercent);

  const ramPath = toSmoothPath(ramCoords);
  const cpuPath = toSmoothPath(cpuCoords);
  const ramAreaPath =
    ramCoords.length > 0
      ? `${ramPath} L ${ramCoords[ramCoords.length - 1].x.toFixed(1)} ${(height - padY).toFixed(1)} L ${ramCoords[0].x.toFixed(1)} ${(height - padY).toFixed(1)} Z`
      : "";

  const activeIdx =
    hoverIdx !== null && hoverIdx >= 0 && hoverIdx < points.length ? hoverIdx : null;
  const activePoint = activeIdx !== null ? points[activeIdx] : null;
  const activeRamCoord = activeIdx !== null ? ramCoords[activeIdx] : null;
  const activeCpuCoord = activeIdx !== null ? cpuCoords[activeIdx] : null;

  const displayRam = activePoint?.ramPercent ?? points[points.length - 1]?.ramPercent ?? 0;
  const displayCpu = activePoint?.cpuPercent ?? points[points.length - 1]?.cpuPercent ?? 0;
  const lastRamCoord = ramCoords[ramCoords.length - 1];
  const midTick = Math.round((domainMin + domainMax) / 2);

  const handleMouseMove = (e: MouseEvent<SVGSVGElement>) => {
    if (points.length === 0) return;
    const rect = e.currentTarget.getBoundingClientRect();
    const relX = ((e.clientX - rect.left) / Math.max(rect.width, 1)) * width;
    const clampedX = Math.max(padLeft, Math.min(width - padRight, relX));
    const ratio = (clampedX - padLeft) / Math.max(plotW, 1);
    const idx = Math.round(ratio * Math.max(points.length - 1, 0));
    setHoverIdx(Math.max(0, Math.min(points.length - 1, idx)));
  };

  return (
    <div className="space-y-2.5">
      <div className="flex items-center justify-between text-[11px]">
        <div className="flex items-center gap-3.5">
          <span className="aegis-text-primary inline-flex items-center gap-1.5 font-semibold">
            <span
              className="h-2 w-2 rounded-full"
              style={{ backgroundColor: "var(--chart-stroke)" }}
            />
            RAM <span className="tabular-nums">{displayRam}%</span>
          </span>
          <span className="aegis-text-muted inline-flex items-center gap-1.5 font-medium">
            <span
              className="h-2 w-2 rounded-full"
              style={{ backgroundColor: "var(--chart-secondary)" }}
            />
            CPU <span className="tabular-nums">{displayCpu}%</span>
          </span>
        </div>
        <span className="aegis-text-muted text-[10px] font-medium tabular-nums">
          {activePoint ? activePoint.label : `${domainMin}–${domainMax}%`}
        </span>
      </div>

      <div className="relative">
        <svg
          viewBox={`0 0 ${width} ${height}`}
          className="h-32 w-full cursor-crosshair overflow-visible"
          role="img"
          aria-label={t.dashboard.splineChartAria}
          onMouseMove={handleMouseMove}
          onMouseLeave={() => setHoverIdx(null)}
        >
          <defs>
            <linearGradient id="aegisRamFill" x1="0" y1="0" x2="0" y2="1">
              <stop offset="0%" stopColor="var(--chart-stroke)" stopOpacity="0.16" />
              <stop offset="100%" stopColor="var(--chart-stroke)" stopOpacity="0.0" />
            </linearGradient>
          </defs>

          {[domainMax, midTick, domainMin].map((tick) => {
            const y = padY + (1 - (tick - domainMin) / span) * plotH;
            return (
              <g key={tick}>
                <text
                  x={0}
                  y={y + 3}
                  fill="var(--text-muted)"
                  fontSize="9.5"
                  className="tabular-nums"
                >
                  {tick}%
                </text>
                <line
                  x1={padLeft}
                  y1={y}
                  x2={width - padRight}
                  y2={y}
                  stroke="var(--subtle-border)"
                  strokeDasharray="3 4"
                />
              </g>
            );
          })}

          {ramAreaPath && <path d={ramAreaPath} fill="url(#aegisRamFill)" />}

          <path
            d={cpuPath}
            fill="none"
            stroke="var(--chart-secondary)"
            strokeWidth="1.75"
            strokeDasharray="4 4"
            strokeLinecap="round"
          />

          <path
            d={ramPath}
            fill="none"
            stroke="var(--chart-stroke)"
            strokeWidth="2.4"
            strokeLinecap="round"
          />

          {activeRamCoord && activeCpuCoord && (
            <g>
              <line
                x1={activeRamCoord.x}
                y1={padY}
                x2={activeRamCoord.x}
                y2={height - padY}
                stroke="var(--chart-secondary)"
                strokeWidth="1"
                strokeDasharray="2 3"
                opacity="0.7"
              />
              <circle
                cx={activeCpuCoord.x}
                cy={activeCpuCoord.y}
                r="3.2"
                fill="var(--chart-secondary)"
                stroke="rgba(255,255,255,0.85)"
                strokeWidth="1.2"
              />
              <circle
                cx={activeRamCoord.x}
                cy={activeRamCoord.y}
                r="6.2"
                fill="var(--subtle-bg)"
              />
              <circle
                cx={activeRamCoord.x}
                cy={activeRamCoord.y}
                r="3.4"
                fill="var(--chart-stroke)"
                stroke="rgba(255,255,255,0.92)"
                strokeWidth="1.4"
              />
            </g>
          )}

          {activeIdx === null && lastRamCoord && (
            <g>
              <circle cx={lastRamCoord.x} cy={lastRamCoord.y} r="6.5" fill="var(--subtle-bg)" />
              <circle
                cx={lastRamCoord.x}
                cy={lastRamCoord.y}
                r="3.3"
                fill="var(--chart-stroke)"
                stroke="rgba(255,255,255,0.9)"
                strokeWidth="1.5"
              />
            </g>
          )}
        </svg>

        {activePoint && activeRamCoord && (
          <div
            className="aegis-sticky-glass pointer-events-none absolute -top-1 z-10 rounded-xl px-2.5 py-1.5 text-[10px] font-medium shadow-sm"
            style={{
              left: `${Math.min(72, Math.max(8, (activeRamCoord.x / width) * 100))}%`,
              transform: "translateX(-50%)",
            }}
          >
            <div className="aegis-text-muted tabular-nums">{activePoint.label}</div>
            <div className="mt-0.5 flex items-center gap-2 whitespace-nowrap tabular-nums">
              <span className="aegis-text-primary font-semibold">RAM {activePoint.ramPercent}%</span>
              <span className="aegis-text-secondary">CPU {activePoint.cpuPercent}%</span>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
