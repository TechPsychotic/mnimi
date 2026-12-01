import { lazy, Suspense, useEffect, useState } from "react";

const ShaderBg = lazy(() => import("./ShaderBg"));

/** Wallpaper behind the glass. A static CSS gradient paints instantly; the
 * shadergradient canvas loads behind it. Frozen for reduced motion, when the tab
 * is hidden, and on phones (battery). */
export function Background() {
  const lowPower = matchMedia("(pointer: coarse)").matches;
  const [still, setStill] = useState(() => lowPower || matchMedia("(prefers-reduced-motion: reduce)").matches);
  useEffect(() => {
    const on = () => setStill(lowPower || document.hidden || matchMedia("(prefers-reduced-motion: reduce)").matches);
    document.addEventListener("visibilitychange", on);
    return () => document.removeEventListener("visibilitychange", on);
  }, [lowPower]);
  return (
    <div className="bg" aria-hidden>
      <div className="bg-fallback" />
      <Suspense fallback={null}>
        <ShaderBg still={still} lowPower={lowPower} />
      </Suspense>
      <div className="bg-vignette" />
    </div>
  );
}
