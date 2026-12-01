import { useLayoutEffect, useRef, useState } from "react";
import { LiquidGlass } from "./LiquidGlass";

/** iOS-26-style selection lens: a small liquid-glass bubble that springs to the
 * item marked `data-lens-on` inside `host`, magnifying what it sits over.
 * The host must be position:relative; the lens ignores pointer events. */
export function Lens({ host, dep, radius = 999, pad = 0, accent = true }: { host: React.RefObject<HTMLElement | null>; dep: unknown; radius?: number; pad?: number; accent?: boolean }) {
  const [r, setR] = useState<{ x: number; y: number; w: number; h: number } | null>(null);
  const [moving, setMoving] = useState(false);
  const first = useRef(true);
  const [tick, setTick] = useState(0);

  useLayoutEffect(() => {
    const h = host.current;
    if (!h) {
      // Host refs forwarded through components attach after this child's
      // layout effect; try again next frame.
      const raf = requestAnimationFrame(() => setTick((t) => t + 1));
      return () => cancelAnimationFrame(raf);
    }
    const measure = () => {
      const el = h.querySelector<HTMLElement>("[data-lens-on='true']");
      if (!el) return setR(null);
      setR({ x: el.offsetLeft - pad, y: el.offsetTop - pad, w: el.offsetWidth + pad * 2, h: el.offsetHeight + pad * 2 });
    };
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(h);
    if (!first.current) {
      setMoving(true);
      const t = setTimeout(() => setMoving(false), 420);
      return () => {
        clearTimeout(t);
        ro.disconnect();
      };
    }
    first.current = false;
    return () => ro.disconnect();
  }, [host, dep, pad, tick]);

  if (!r) return null;
  return (
    <LiquidGlass
      as="span"
      className={`lens ${moving ? "moving" : ""} ${accent ? "accent" : ""}`}
      radius={Math.min(radius, r.h / 2)}
      bezel={Math.max(4, Math.min(14, r.h * 0.32))}
      refraction={8}
      magnify={0.08}
      blur={0}
      saturate={190}
      aberration={0.25}
      ring={false}
      style={{ left: r.x, top: r.y, width: r.w, height: r.h }}
      aria-hidden
    />
  );
}
