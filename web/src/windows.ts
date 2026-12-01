import { create } from "zustand";

export const TOPBAR_H = 44;
export const DOCK_H = 86;
export const MIN_W = 320;
export const MIN_H = 220;

export type AppId = "photos" | "files" | "albums" | "upload" | "settings";

export const APPS: { id: AppId; title: string; icon: string; def: { x: number; y: number; w: number; h: number } }[] = [
  { id: "photos", title: "Photos", icon: "photos", def: { x: 0.03, y: 0.03, w: 0.6, h: 0.9 } },
  { id: "files", title: "Files", icon: "folder", def: { x: 0.36, y: 0.08, w: 0.42, h: 0.62 } },
  { id: "albums", title: "Albums", icon: "albums", def: { x: 0.64, y: 0.03, w: 0.33, h: 0.6 } },
  { id: "upload", title: "Upload", icon: "upload", def: { x: 0.66, y: 0.5, w: 0.3, h: 0.42 } },
  { id: "settings", title: "Settings", icon: "settings", def: { x: 0.3, y: 0.12, w: 0.4, h: 0.7 } },
];

export type Win = { open: boolean; min: boolean; max: boolean; x: number; y: number; w: number; h: number; z: number };

type WinStore = {
  wins: Record<AppId, Win>;
  topZ: number;
  open: (id: AppId) => void;
  close: (id: AppId) => void;
  focus: (id: AppId) => void;
  toggleMin: (id: AppId) => void;
  toggleMax: (id: AppId) => void;
  setRect: (id: AppId, r: Partial<Pick<Win, "x" | "y" | "w" | "h">>) => void;
  reset: () => void;
};

const KEY = "mnimi.windows.v1";

function defaults(): Record<AppId, Win> {
  const W = Math.max(900, window.innerWidth);
  const H = Math.max(600, window.innerHeight - TOPBAR_H - DOCK_H);
  const out = {} as Record<AppId, Win>;
  APPS.forEach((a, i) => {
    out[a.id] = {
      open: a.id === "photos" || a.id === "albums",
      min: false,
      max: false,
      x: Math.round(a.def.x * W),
      y: Math.round(a.def.y * H),
      w: Math.max(MIN_W, Math.round(a.def.w * W)),
      h: Math.max(MIN_H, Math.round(a.def.h * H)),
      z: i + 1,
    };
  });
  return out;
}

function load(): Record<AppId, Win> {
  const d = defaults();
  try {
    const s = JSON.parse(localStorage.getItem(KEY) ?? "null");
    if (s) for (const k of Object.keys(d) as AppId[]) if (s[k]) d[k] = { ...d[k], ...s[k] };
  } catch {
    /* ignore */
  }
  return d;
}

export const useWindows = create<WinStore>((set, get) => {
  const save = () => localStorage.setItem(KEY, JSON.stringify(get().wins));
  const upd = (id: AppId, p: Partial<Win>, raise = false) => {
    set((s) => {
      const topZ = raise ? s.topZ + 1 : s.topZ;
      return { topZ, wins: { ...s.wins, [id]: { ...s.wins[id], ...p, ...(raise ? { z: topZ } : {}) } } };
    });
    save();
  };
  const wins = load();
  return {
    wins,
    topZ: Math.max(...Object.values(wins).map((w) => w.z)) + 1,
    open: (id) => upd(id, { open: true, min: false }, true),
    close: (id) => upd(id, { open: false, max: false }),
    focus: (id) => get().wins[id].z !== get().topZ && upd(id, {}, true),
    toggleMin: (id) => upd(id, { min: !get().wins[id].min }, !get().wins[id].min ? false : true),
    toggleMax: (id) => upd(id, { max: !get().wins[id].max }, true),
    setRect: (id, r) => upd(id, r),
    reset: () => {
      localStorage.removeItem(KEY);
      set({ wins: defaults() });
    },
  };
});
