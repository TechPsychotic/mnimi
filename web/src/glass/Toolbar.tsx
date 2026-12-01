import { useEffect, useRef } from "react";
import { LiquidGlass } from "./LiquidGlass";

/** Floating glass toolbar pinned over an app's scrolling content. Publishes its
 * height as --tb-h on the parent .app so content scrolls *under* it. */
export function Toolbar({ children, className = "" }: { children: React.ReactNode; className?: string }) {
  const ref = useRef<HTMLElement>(null);
  useEffect(() => {
    const el = ref.current;
    const host = el?.parentElement;
    if (!el || !host) return;
    const ro = new ResizeObserver(() => host.style.setProperty("--tb-h", `${el.offsetHeight}px`));
    ro.observe(el);
    return () => {
      ro.disconnect();
      host.style.removeProperty("--tb-h");
    };
  }, []);
  return (
    <LiquidGlass ref={ref} className={`toolbar ${className}`} radius={23} bezel={24} refraction={34} magnify={0.03} blur={3} saturate={210} aberration={0.25} tint="rgba(6,9,22,0.3)">
      {children}
    </LiquidGlass>
  );
}
