import aegisLogoUrl from "../assets/aegis-logo.png";

export type AegisLogoSize = "xs" | "sm" | "md" | "lg" | "xl" | number;

interface AegisLogoProps {
  size?: AegisLogoSize;
  className?: string;
  paddingClassName?: string;
  alt?: string;
}

const SIZE_MAP: Record<Exclude<AegisLogoSize, number>, number> = {
  xs: 20,
  sm: 28,
  md: 36,
  lg: 48,
  xl: 60,
};

/**
 * Single Source of Truth for the official AegisPC brand logo.
 * Bundles `src/assets/aegis-logo.png` (256x256 RGBA, lossless Lanczos derived from `logo.png`).
 * Rendered unaltered inside a clean pearl frosted squircle so the dark glass mark stays crisp
 * on both Dark Smoked and Light Frost themes.
 */
export function AegisLogo({
  size = "md",
  className = "",
  paddingClassName,
  alt = "AegisPC",
}: AegisLogoProps) {
  const px = typeof size === "number" ? size : SIZE_MAP[size];
  const pad = paddingClassName ?? (px <= 22 ? "p-0.5" : px <= 38 ? "p-1" : "p-1.5");

  return (
    <span
      style={{ width: px, height: px }}
      className={`inline-flex shrink-0 items-center justify-center overflow-hidden rounded-[22%] bg-white/95 shadow-xs ring-1 ring-white/15 ${pad} ${className}`}
    >
      <img
        src={aegisLogoUrl}
        alt={alt}
        draggable={false}
        className="h-full w-full select-none object-contain"
      />
    </span>
  );
}
