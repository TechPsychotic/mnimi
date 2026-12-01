// Displacement maps for liquid glass, generated per element size.
//
// Model: a slab of glass whose edge is a convex bezel of width `bezel` around a
// rounded rectangle. Inside the bezel the surface curves away, so light bends
// toward the centre: a pixel near the rim samples the backdrop from further in
// (compressed, lens-like). Optionally the whole slab magnifies (`magnify`), the
// way Apple's selection lenses enlarge what they pass over.
//
// Encoding (feDisplacementMap, xChannel=R, yChannel=G):
//   channel = 0.5 + v / (2 * maxPx), primitive scale = 2 * maxPx
// so the returned `scale` turns channel values back into CSS-px offsets.

export type GlassMap = { url: string; scale: number; canvas: HTMLCanvasElement; w: number; h: number };

const cache = new Map<string, GlassMap>();
const MAX_SIDE = 360; // map resolution cap; feImage stretches it to the element

function sdRoundRect(px: number, py: number, hw: number, hh: number, r: number) {
  const qx = Math.abs(px) - hw + r;
  const qy = Math.abs(py) - hh + r;
  return Math.min(Math.max(qx, qy), 0) + Math.hypot(Math.max(qx, 0), Math.max(qy, 0)) - r;
}

export function displacementMap(w: number, h: number, radius: number, bezel: number, refraction: number, magnify = 0): GlassMap {
  // Quantise so a resizing surface doesn't regenerate on every pixel.
  w = Math.max(8, Math.round(w / 4) * 4);
  h = Math.max(8, Math.round(h / 4) * 4);
  radius = Math.min(radius, w / 2, h / 2);
  bezel = Math.max(2, Math.min(bezel, Math.min(w, h) / 2 - 1));
  const key = `${w}x${h}r${radius}b${bezel}f${refraction}m${magnify}`;
  const hit = cache.get(key);
  if (hit) return hit;

  const k = Math.min(1, MAX_SIDE / Math.max(w, h));
  const cw = Math.max(2, Math.round(w * k));
  const ch = Math.max(2, Math.round(h * k));
  const hw = w / 2;
  const hh = h / 2;
  const e = 0.75;
  const vx = new Float32Array(cw * ch);
  const vy = new Float32Array(cw * ch);
  let max = 1;

  for (let j = 0; j < ch; j++) {
    for (let i = 0; i < cw; i++) {
      const x = ((i + 0.5) / cw) * w - hw;
      const y = ((j + 0.5) / ch) * h - hh;
      const dist = -sdRoundRect(x, y, hw, hh, radius); // >0 inside, px from rim
      let dx = 0;
      let dy = 0;
      if (dist > 0) {
        if (magnify > 0) {
          // Sample closer to the centre → content appears enlarged.
          dx -= x * magnify;
          dy -= y * magnify;
        }
        if (dist < bezel) {
          const nx = sdRoundRect(x + e, y, hw, hh, radius) - sdRoundRect(x - e, y, hw, hh, radius);
          const ny = sdRoundRect(x, y + e, hw, hh, radius) - sdRoundRect(x, y - e, hw, hh, radius);
          const nl = Math.hypot(nx, ny) || 1;
          // Convex profile: steepest at the rim, easing to flat where the bezel
          // meets the face. A softer falloff (1.5) spreads the lensing across
          // the whole bezel so it reads, instead of a hairline at the edge.
          const t = dist / bezel;
          const mag = refraction * Math.pow(1 - t, 1.5);
          dx -= (nx / nl) * mag;
          dy -= (ny / nl) * mag;
        }
      }
      const p = j * cw + i;
      vx[p] = dx;
      vy[p] = dy;
      max = Math.max(max, Math.abs(dx), Math.abs(dy));
    }
  }

  const canvas = document.createElement("canvas");
  canvas.width = cw;
  canvas.height = ch;
  const ctx = canvas.getContext("2d")!;
  const img = ctx.createImageData(cw, ch);
  const d = img.data;
  for (let p = 0; p < cw * ch; p++) {
    d[p * 4] = Math.round((0.5 + vx[p] / (2 * max)) * 255);
    d[p * 4 + 1] = Math.round((0.5 + vy[p] / (2 * max)) * 255);
    d[p * 4 + 2] = 128;
    d[p * 4 + 3] = 255;
  }
  ctx.putImageData(img, 0, 0);
  const out = { url: canvas.toDataURL("image/png"), scale: 2 * max, canvas, w, h };
  if (cache.size > 96) cache.delete(cache.keys().next().value!);
  cache.set(key, out);
  return out;
}

const crops = new Map<string, string>();

/** The part of `map` under element-space rect [x, y, w, h], as its own small
 * image. Ring strips use these so each filter rasterises only a strip-sized
 * map (feImage on the full map every frame is what kills the frame rate). */
export function cropMap(map: GlassMap, x: number, y: number, w: number, h: number): string {
  const key = `${map.url.length}:${map.url.slice(-24)}:${x},${y},${w},${h}`;
  const hit = crops.get(key);
  if (hit) return hit;
  const sx = map.canvas.width / map.w;
  const sy = map.canvas.height / map.h;
  const c = document.createElement("canvas");
  c.width = Math.max(1, Math.round(w * sx));
  c.height = Math.max(1, Math.round(h * sy));
  c.getContext("2d")!.drawImage(map.canvas, x * sx, y * sy, w * sx, h * sy, 0, 0, c.width, c.height);
  const url = c.toDataURL("image/png");
  if (crops.size > 256) crops.delete(crops.keys().next().value!);
  crops.set(key, url);
  return url;
}
