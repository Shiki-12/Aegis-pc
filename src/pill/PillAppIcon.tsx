import { useState } from "react";
import { AppWindow, Code2, Cpu, Globe, MessageSquare, Music, Shield } from "lucide-react";

interface PillAppIconProps {
  iconDataUrl?: string | null;
  processName: string;
  isDark: boolean;
  size?: number;
}

function pickFallbackIcon(processName: string) {
  const lower = processName.toLowerCase();
  if (
    lower.includes("chrome") ||
    lower.includes("msedge") ||
    lower.includes("firefox") ||
    lower.includes("brave")
  ) {
    return Globe;
  }
  if (lower.includes("code") || lower.includes("node") || lower.includes("cargo")) {
    return Code2;
  }
  if (lower.includes("discord") || lower.includes("slack") || lower.includes("teams")) {
    return MessageSquare;
  }
  if (lower.includes("spotify") || lower.includes("vlc")) {
    return Music;
  }
  if (lower.includes("system") || lower.includes("svchost") || lower.includes("lsass")) {
    return Shield;
  }
  if (lower.includes("explorer") || lower.includes("dwm")) {
    return Cpu;
  }
  return AppWindow;
}

export function PillAppIcon({
  iconDataUrl,
  processName,
  isDark,
  size = 24,
}: PillAppIconProps) {
  const [imgFailed, setImgFailed] = useState(false);
  const showRealIcon = Boolean(iconDataUrl) && !imgFailed;
  const Fallback = pickFallbackIcon(processName);

  return (
    <span
      className={`flex shrink-0 items-center justify-center overflow-hidden rounded-lg ${
        isDark ? "bg-white/10 text-zinc-200" : "bg-black/6 text-zinc-700"
      }`}
      style={{ width: size, height: size }}
    >
      {showRealIcon ? (
        <img
          src={iconDataUrl!}
          alt={processName}
          width={size - 4}
          height={size - 4}
          className="h-full w-full object-contain p-0.5"
          draggable={false}
          onError={() => setImgFailed(true)}
        />
      ) : (
        <Fallback className="h-3.5 w-3.5" />
      )}
    </span>
  );
}
