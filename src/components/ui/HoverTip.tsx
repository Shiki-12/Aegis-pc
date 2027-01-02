import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";

interface HoverTipProps {
  label: string;
  children: ReactNode;
  side?: "top" | "bottom" | "right";
  className?: string;
}

export function HoverTip({ label, children, side = "bottom", className = "" }: HoverTipProps) {
  const anchorRef = useRef<HTMLSpanElement | null>(null);
  const [open, setOpen] = useState(false);
  const [pos, setPos] = useState({ top: 0, left: 0 });

  useLayoutEffect(() => {
    if (!open || !anchorRef.current) return;
    const rect = anchorRef.current.getBoundingClientRect();
    if (side === "right") {
      setPos({ top: rect.top + rect.height / 2, left: rect.right + 8 });
      return;
    }
    if (side === "top") {
      setPos({ top: rect.top - 8, left: rect.left + rect.width / 2 });
      return;
    }
    setPos({ top: rect.bottom + 8, left: rect.left + rect.width / 2 });
  }, [open, side]);

  const transform =
    side === "right" ? "translateY(-50%)" : side === "top" ? "translate(-50%, -100%)" : "translateX(-50%)";

  return (
    <span
      ref={anchorRef}
      className={`group/tip relative inline-flex ${className}`.trim()}
      onMouseEnter={() => setOpen(true)}
      onMouseLeave={() => setOpen(false)}
      onFocus={() => setOpen(true)}
      onBlur={() => setOpen(false)}
    >
      {children}
      {open &&
        createPortal(
          <span
            role="tooltip"
            className="pointer-events-none fixed z-[90] whitespace-nowrap rounded-lg bg-[#141416] px-2 py-1 text-[10.5px] font-semibold text-white shadow-lg"
            style={{ top: pos.top, left: pos.left, transform }}
          >
            {label}
          </span>,
          document.body,
        )}
    </span>
  );
}
