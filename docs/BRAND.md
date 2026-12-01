# mními brand

- **Mark:** a single italic μ — the micro sign (U+00B5) from **Noto Serif Italic**
  (SIL Open Font License 1.1), chosen for its calligraphic tail. Outline only; no
  tile, bevel or glint in the bare mark.
- **Metal:** champagne-platinum vertical gradient `#fffdf8 → #d8d3c8 → #8f897e
  (horizon band) → #ece8df → #aaa598`.
- **App icon / favicon** (`web/public/mu.svg`): matte `#0b0b0e` squircle, glyph
  at 78% with a hairline same-gradient stroke so it holds at 16 px.
- Regenerate outlines: `cd tools/brand && npm i opentype.js && node build-logo.mjs`
  (writes `mark.svg`, `icon.svg`, `glyph.d`; paste `glyph.d` into `MU_PATH`).

## Theme — liquid glass

- **Palette:** ink `#04060c` sheets; accents **royal blue `#3563ff`** and
  **emerald `#19c98f`** (accent glass = translucent royal→emerald gradient).
  The μ stays platinum.
- **Wallpaper:** ruucm/shadergradient sphere (royal blue / emerald on near-black),
  lazy-loaded; frozen for reduced motion, unmounted behind the phone gallery. Tune live (dev server only) with
  `?sg=<shadergradient.co query string>`.
- **Glass** (`web/src/glass/`): refraction ported from rdev/liquid-glass-react
  (MIT) — SVG displacement over a backdrop, with a per-surface convex-bezel map,
  chromatic fringing, pointer-tracked specular rim and volumetric shine.
  Glass is the *control layer* (toolbars, dock, tab bar, viewer controls,
  selection lenses) floating over content on solid sheets.
- **Chrome (top bar):** one compact glass pill on one side — desktop: μ ·
  clock · avatar at top-left; phone: μ · search · avatar, widening only while
  searching. No full-width bars.
- **Lensing:** thick bezels (20–32 px) with strong refraction and slight
  magnification on floating controls; the selection lens springs between
  tabs/chips and magnifies ~8%.
- **Performance rules:** big surfaces use ring mode — refraction only in four
  overlapping edge strips (each `bezel + refraction` thick, masked to the outer
  bezel, own cropped map, no chromatic pass), with the fill applied once on the
  shared tint layer (per-layer fills composited unevenly → "panel" glitches).
  Full-area filters on window-sized elements cost ~25 fps. Measured ~56 fps
  with two windows + toolbar + dock + lens over the animated wallpaper. Never put `mix-blend-mode` inside a glass surface: it
  makes the surface a backdrop root and blur/refraction silently disappear.
- **Sign-in hero:** paper-design/shaders `LiquidMetal` μ.
