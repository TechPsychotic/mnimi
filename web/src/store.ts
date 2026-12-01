import { create } from "zustand";
import type { Asset, User } from "./api";

type AppState = {
  user: User | null;
  setUser: (u: User | null) => void;

  /** Bumped whenever library contents change; views refetch on it. */
  rev: number;
  bump: () => void;

  /** Lightbox: the list being browsed and the current index. */
  viewer: { list: Asset[]; index: number } | null;
  openViewer: (list: Asset[], index: number) => void;
  closeViewer: () => void;
  stepViewer: (d: number) => void;
  patchInViewer: (a: Asset) => void;

  toast: string | null;
  showToast: (t: string) => void;
};

let toastTimer: ReturnType<typeof setTimeout> | undefined;

export const useApp = create<AppState>((set, get) => ({
  user: null,
  setUser: (user) => set({ user }),
  rev: 0,
  bump: () => set((s) => ({ rev: s.rev + 1 })),
  viewer: null,
  openViewer: (list, index) => set({ viewer: { list, index } }),
  closeViewer: () => set({ viewer: null }),
  stepViewer: (d) => {
    const v = get().viewer;
    if (!v) return;
    const index = Math.max(0, Math.min(v.list.length - 1, v.index + d));
    set({ viewer: { ...v, index } });
  },
  patchInViewer: (a) => {
    const v = get().viewer;
    if (!v) return;
    set({ viewer: { ...v, list: v.list.map((x) => (x.id === a.id ? a : x)) } });
  },
  toast: null,
  showToast: (toast) => {
    clearTimeout(toastTimer);
    set({ toast });
    toastTimer = setTimeout(() => set({ toast: null }), 2600);
  },
}));
