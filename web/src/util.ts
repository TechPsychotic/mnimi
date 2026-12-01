import type { Asset, SourceKind } from "./api";

export function fmtBytes(n: number): string {
  if (!n) return "0 B";
  const u = ["B", "KB", "MB", "GB", "TB"];
  const i = Math.min(u.length - 1, Math.floor(Math.log(n) / Math.log(1024)));
  return `${(n / 1024 ** i).toFixed(i >= 2 ? 1 : 0)} ${u[i]}`;
}

// taken_at is wall-clock time encoded as UTC, so always format in UTC.
const dayFmt = new Intl.DateTimeFormat(undefined, { weekday: "short", day: "numeric", month: "short", year: "numeric", timeZone: "UTC" });
const dayFmtNoYear = new Intl.DateTimeFormat(undefined, { weekday: "short", day: "numeric", month: "short", timeZone: "UTC" });
const fullFmt = new Intl.DateTimeFormat(undefined, { dateStyle: "full", timeStyle: "short", timeZone: "UTC" });
const monthFmt = new Intl.DateTimeFormat(undefined, { month: "long", year: "numeric", timeZone: "UTC" });

export const dayKey = (ts: number) => Math.floor(ts / 86400);

export function fmtDay(ts: number): string {
  const nowWall = Date.now() / 1000 - new Date().getTimezoneOffset() * 60;
  const d = dayKey(ts);
  const today = dayKey(nowWall);
  if (d === today) return "Today";
  if (d === today - 1) return "Yesterday";
  const sameYear = new Date(ts * 1000).getUTCFullYear() === new Date(nowWall * 1000).getUTCFullYear();
  return (sameYear ? dayFmtNoYear : dayFmt).format(new Date(ts * 1000));
}
export const fmtFull = (ts: number) => fullFmt.format(new Date(ts * 1000));
export const fmtMonth = (ts: number) => monthFmt.format(new Date(ts * 1000));
export const fmtDate = (ts: number) => new Date(ts * 1000).toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" });

export function fmtDuration(s: number | null): string {
  if (!s) return "";
  const m = Math.floor(s / 60);
  const r = Math.floor(s % 60);
  return `${m}:${String(r).padStart(2, "0")}`;
}

export const SOURCE_LABEL: Record<SourceKind, string> = {
  camera: "Camera",
  screenshot: "Screenshots",
  download: "Downloads",
  messaging: "Messaging",
  scan: "Scans",
  edited: "Edited",
  other: "Other",
};

export const aspect = (a: Asset) => (a.width && a.height ? a.width / a.height : 1);

export type Row = { items: Asset[]; height: number };

/** Justified rows (Google-Photos style): fill each row to the container width. */
export function justify(items: Asset[], width: number, target: number, gap: number): Row[] {
  const rows: Row[] = [];
  let cur: Asset[] = [];
  let sum = 0;
  for (const a of items) {
    const r = Math.min(3, Math.max(0.4, aspect(a)));
    cur.push(a);
    sum += r;
    const h = (width - gap * (cur.length - 1)) / sum;
    if (h <= target) {
      rows.push({ items: cur, height: h });
      cur = [];
      sum = 0;
    }
  }
  if (cur.length) rows.push({ items: cur, height: Math.min(target, (width - gap * (cur.length - 1)) / sum) });
  return rows;
}

export function groupByDay(items: Asset[]): { day: number; ts: number; items: Asset[] }[] {
  const out: { day: number; ts: number; items: Asset[] }[] = [];
  for (const a of items) {
    const d = dayKey(a.taken_at);
    const last = out[out.length - 1];
    if (last && last.day === d) last.items.push(a);
    else out.push({ day: d, ts: a.taken_at, items: [a] });
  }
  return out;
}

export function fileKind(a: Asset): string {
  const m = a.mime;
  const n = a.filename.toLowerCase();
  if (a.media === "photo") return "image";
  if (a.media === "video") return "video";
  if (m === "application/pdf") return "pdf";
  if (m.startsWith("audio/")) return "audio";
  if (m.startsWith("text/") || /\.(md|txt|json|csv|log|ya?ml|toml)$/.test(n)) return "text";
  if (/\.(docx?|odt|rtf|pages)$/.test(n)) return "doc";
  if (/\.(xlsx?|ods|numbers)$/.test(n)) return "sheet";
  if (/\.(pptx?|odp|key)$/.test(n)) return "slides";
  if (/\.(zip|rar|7z|tar|gz|xz|bz2)$/.test(n)) return "archive";
  return "file";
}
