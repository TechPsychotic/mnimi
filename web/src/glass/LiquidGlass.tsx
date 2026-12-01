// Liquid glass surface.
//
// The refraction pipeline is ported from rdev/liquid-glass-react
// (MIT, © 2025 Max Rovensky): a backdrop-blurred layer carries an SVG filter
// whose feDisplacementMap bends the backdrop, with per-channel displacement for
// chromatic fringing and a specular rim. Changes for mními:
//  • layout-friendly (no forced centring/translate, no Tailwind);
//  • the displacement map is generated for each surface's real size + corner
//    radius (convex bezel + optional magnification), tracked by ResizeObserver;
//  • "ring" mode for big surfaces (windows): refraction runs only in four thin
//    edge strips that share one map, so a window costs a few % of a full-area
//    filter while its edges still bend what's behind;
//  • one global pointer light (glass/light.ts) instead of per-surface state.
//
// Chromium renders displacement. Safari/Firefox get the clear layer + rim.
//
// Rule: no mix-blend-mode on anything inside a glass surface — it makes the
// surface an isolated group (a backdrop root) and the backdrop goes blank.

import { forwardRef, useEffect, useId, useImperativeHandle, useRef, useState } from "react";
import { cropMap, displacementMap, type GlassMap } from "./displacement";
import { registerSurface } from "./light";

const isChromium = typeof navigator !== "undefined" && /Chrome\//.test(navigator.userAgent) && !/Firefox\//.test(navigator.userAgent);

export type GlassProps = React.HTMLAttributes<HTMLElement> & {
  as?: "div" | "nav" | "header" | "section" | "aside" | "button" | "form" | "span";
  radius?: number;
  /** Bezel width in px (the curved rim that refracts). */
  bezel?: number;
  /** Max displacement in px at the rim. */
  refraction?: number;
  /** Whole-surface magnification (0–0.3), for lenses. */
  magnify?: number;
  /** Backdrop blur in px (0 = perfectly clear glass). */
  blur?: number;
  saturate?: number;
  /** Chromatic aberration strength (0–1). */
  aberration?: number;
  /** Tint over the glass (CSS colour). */
  tint?: string;
  /** Refract only along the edges (auto for large surfaces). */
  ring?: boolean;
  /** Ring mode: fill of the frosted interior (inside the lens rim). */
  fill?: string;
  /** Pause map regeneration (e.g. while resizing). */
  frozen?: boolean;
  type?: "button" | "submit";
  disabled?: boolean;
};

type Box = { w: number; h: number };

function Filter({ id, href, scale: s, ab, size }: { id: string; href: string; scale: number; ab: number; size: Box }) {
  return (
    <filter id={id} x="0" y="0" width={size.w} height={size.h} filterUnits="userSpaceOnUse" primitiveUnits="userSpaceOnUse" colorInterpolationFilters="sRGB">
      <feImage href={href} x="0" y="0" width={size.w} height={size.h} preserveAspectRatio="none" result="map" />
      <feDisplacementMap in="SourceGraphic" in2="map" scale={s} xChannelSelector="R" yChannelSelector="G" result="dR" />
      {ab > 0 && (
        <>
          <feDisplacementMap in="SourceGraphic" in2="map" scale={s * (1 + 0.08 * ab)} xChannelSelector="R" yChannelSelector="G" result="dG" />
          <feDisplacementMap in="SourceGraphic" in2="map" scale={s * (1 + 0.16 * ab)} xChannelSelector="R" yChannelSelector="G" result="dB" />
          <feColorMatrix in="dR" type="matrix" values="1 0 0 0 0  0 0 0 0 0  0 0 0 0 0  0 0 0 1 0" result="r" />
          <feColorMatrix in="dG" type="matrix" values="0 0 0 0 0  0 1 0 0 0  0 0 0 0 0  0 0 0 1 0" result="g" />
          <feColorMatrix in="dB" type="matrix" values="0 0 0 0 0  0 0 0 0 0  0 0 1 0 0  0 0 0 1 0" result="b" />
          <feBlend in="r" in2="g" mode="screen" result="rg" />
          <feBlend in="rg" in2="b" mode="screen" />
        </>
      )}
    </filter>
  );
}

export const LiquidGlass = forwardRef<HTMLElement, GlassProps>(function LiquidGlass(
  {
    as = "div",
    radius = 24,
    bezel = 18,
    refraction = 16,
    magnify = 0,
    blur = 3,
    saturate = 180,
    aberration = 0.4,
    tint,
    ring,
    fill = "rgba(8,12,28,0.5)",
    frozen = false,
    className = "",
    style,
    children,
    ...rest
  },
  fref,
) {
  const ref = useRef<HTMLElement>(null);
  useImperativeHandle(fref, () => ref.current!, []);
  const fid = "lg" + useId().replace(/[^a-zA-Z0-9]/g, "");
  const [box, setBox] = useState<Box | null>(null);

  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const unreg = registerSurface(el);
    let t: ReturnType<typeof setTimeout> | undefined;
    const ro = new ResizeObserver(([e]) => {
      const b = e.borderBoxSize?.[0];
      const w = b ? b.inlineSize : el.offsetWidth;
      const h = b ? b.blockSize : el.offsetHeight;
      clearTimeout(t);
      t = setTimeout(() => setBox((s) => (s && Math.abs(s.w - w) < 2 && Math.abs(s.h - h) < 2 ? s : { w, h })), 50);
    });
    ro.observe(el);
    return () => {
      clearTimeout(t);
      ro.disconnect();
      unreg();
    };
  }, []);

  const useRing = ring ?? (box ? box.w * box.h > 150_000 : false);
  const bz = useRing ? Math.min(bezel, 22) : bezel;
  const rf = useRing ? Math.min(refraction, bz) : refraction; // ring strips can't sample past their own width
  const [map, setMap] = useState<GlassMap | null>(null);
  useEffect(() => {
    if (!box || frozen || !isChromium || (rf <= 0 && magnify <= 0)) return;
    setMap(displacementMap(box.w, box.h, radius, bz, rf, useRing ? 0 : magnify));
  }, [box, radius, bz, rf, magnify, frozen, useRing]);

  const Tag = as as React.ElementType;
  const ab = Math.max(0, Math.min(1, aberration));
  const back = `blur(${blur}px) saturate(${saturate}%)`;
  const glassStyle = { backdropFilter: back, WebkitBackdropFilter: back };

  // Ring strips: [x, y, w, h] in element px. Full-length and overlapping at the
  // corners, each `bz + rf` thick so displaced samples never fall outside its
  // own backdrop; a mask then shows only the outer `bz` band. Because the
  // strip's inner edge (where blur clamps) is masked away, strips use the same
  // frost as the core, and the fill is applied once on the shared tint layer
  // (per-layer fills composited unevenly and showed as panels).
  const T = bz + rf;
  const strips: [number, number, number, number, string][] =
    useRing && box
      ? [
          [0, 0, box.w, T, `linear-gradient(to bottom, #000 ${bz}px, transparent ${bz}px)`],
          [0, box.h - T, box.w, T, `linear-gradient(to top, #000 ${bz}px, transparent ${bz}px)`],
          [0, 0, T, box.h, `linear-gradient(to right, #000 ${bz}px, transparent ${bz}px)`],
          [box.w - T, 0, T, box.h, `linear-gradient(to left, #000 ${bz}px, transparent ${bz}px)`],
        ]
      : [];

  return (
    <Tag
      ref={ref}
      className={`lg ${className}`}
      style={{ "--lg-r": `${radius}px`, ...(useRing ? { "--lg-tint": fill } : tint ? { "--lg-tint": tint } : {}), ...style } as React.CSSProperties}
      {...rest}
    >
      {map && box && (
        <svg className="lg-defs" width="0" height="0" aria-hidden focusable="false">
          {useRing ? (
            // No chromatic pass on ring strips: 3× the filter cost for fringing you
            // can barely see on a frame edge.
            strips.map(([x, y, w, h], i) => <Filter key={i} id={`${fid}s${i}`} href={cropMap(map, x, y, w, h)} scale={map.scale} ab={0} size={{ w, h }} />)
          ) : (
            <Filter id={fid} href={map.url} scale={map.scale} ab={ab} size={box} />
          )}
        </svg>
      )}
      {useRing && box ? (
        <span className="lg-warp lg-ring" aria-hidden>
          <span className="lg-ring-core" style={{ ...glassStyle, inset: bz, borderRadius: Math.max(0, radius - bz) }} />
          {strips.map(([x, y, w, h, mask], i) => (
            <span
              key={i}
              className="lg-strip"
              style={{ ...glassStyle, left: x, top: y, width: w, height: h, maskImage: mask, WebkitMaskImage: mask, filter: map ? `url(#${fid}s${i})` : undefined }}
            />
          ))}
        </span>
      ) : (
        <span className="lg-warp" aria-hidden style={{ ...glassStyle, filter: map ? `url(#${fid})` : undefined }} />
      )}
      <span className="lg-tint" aria-hidden />
      <span className="lg-shine" aria-hidden />
      <span className="lg-rim" aria-hidden />
      {children}
    </Tag>
  );
});
