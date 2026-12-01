// One global "light": the pointer. Every glass surface gets CSS variables
// (--lg-angle, --lg-hot) for its specular rim, written in a single rAF pass —
// no per-surface React state, no re-renders on mouse move.

const surfaces = new Set<HTMLElement>();
let px = window.innerWidth * 0.3;
let py = -200; // default light: above, slightly left (like Apple's top highlight)
let queued = false;

function paint() {
  queued = false;
  for (const el of surfaces) {
    const r = el.getBoundingClientRect();
    const cx = r.left + r.width / 2;
    const cy = r.top + r.height / 2;
    const dx = px - cx;
    const dy = py - cy;
    const angle = (Math.atan2(dy, dx) * 180) / Math.PI + 90; // gradient points at the light
    // Proximity: 1 when the pointer is on/near the surface, fading out ~240px away.
    const ex = Math.max(0, Math.abs(dx) - r.width / 2);
    const ey = Math.max(0, Math.abs(dy) - r.height / 2);
    const hot = Math.max(0, 1 - Math.hypot(ex, ey) / 240);
    el.style.setProperty("--lg-angle", `${angle.toFixed(1)}deg`);
    el.style.setProperty("--lg-hot", hot.toFixed(3));
  }
}

function schedule() {
  if (!queued) {
    queued = true;
    requestAnimationFrame(paint);
  }
}

if (typeof window !== "undefined" && matchMedia("(hover: hover)").matches) {
  window.addEventListener("pointermove", (e) => {
    px = e.clientX;
    py = e.clientY;
    schedule();
  }, { passive: true });
}
window.addEventListener("resize", schedule);

export function registerSurface(el: HTMLElement) {
  surfaces.add(el);
  schedule();
  return () => {
    surfaces.delete(el);
  };
}

export const relight = schedule;
