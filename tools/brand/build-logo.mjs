import opentype from "opentype.js";
import fs from "fs";
const f = opentype.parse(fs.readFileSync("/usr/share/fonts/google-noto-vf/NotoSerif-Italic[wght].ttf").buffer);
const glyph = f.charToGlyph("µ");
const bb = glyph.getPath(0, 0, 100).getBoundingBox();
const w = bb.x2 - bb.x1, h = bb.y2 - bb.y1;
const s = 84 / Math.max(w, h);
const tx = (100 - w * s) / 2 - bb.x1 * s + 1.5, ty = (100 - h * s) / 2 - bb.y1 * s;
const src = glyph.getPath(0, 0, 100);
if (src.commands.some((c) => ["x", "y", "x1", "y1"].some((k) => k in c && !Number.isFinite(c[k])))) throw new Error("NaN in source glyph");
const X = (v) => (v * s + tx).toFixed(2), Y = (v) => (v * s + ty).toFixed(2);
const d = src.commands.map((c) => c.type === "Z" ? "Z" : c.type === "Q" ? `Q${X(c.x1)} ${Y(c.y1)} ${X(c.x)} ${Y(c.y)}` : c.type === "C" ? `C${X(c.x1)} ${Y(c.y1)} ${X(c.x2)} ${Y(c.y2)} ${X(c.x)} ${Y(c.y)}` : `${c.type}${X(c.x)} ${Y(c.y)}`).join("");
const defs = (id) => `<linearGradient id="${id}" x1="24" y1="6" x2="70" y2="96" gradientUnits="userSpaceOnUse">
    <stop offset="0" stop-color="#fffdf8"/>
    <stop offset=".36" stop-color="#d8d3c8"/>
    <stop offset=".53" stop-color="#8f897e"/>
    <stop offset=".62" stop-color="#ece8df"/>
    <stop offset="1" stop-color="#aaa598"/>
  </linearGradient>`;
fs.writeFileSync("mark.svg", `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><defs>${defs("pt")}</defs><path fill="url(#pt)" d="${d}"/></svg>\n`);
// App icon / favicon: matte black squircle, glyph slightly heavier so it survives 16px.
fs.writeFileSync("icon.svg", `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><defs>${defs("pt")}</defs><rect width="100" height="100" rx="23" fill="#0b0b0e"/><g transform="translate(11 11) scale(.78)"><path fill="url(#pt)" stroke="url(#pt)" stroke-width="2.2" stroke-linejoin="round" d="${d}"/></g></svg>\n`);
fs.writeFileSync("glyph.d", d);
