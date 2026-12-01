import { create } from "zustand";
import { browserDevice, uploadFile } from "./api";
import { useApp } from "./store";

export type UpItem = {
  id: number;
  name: string;
  size: number;
  folder?: string;
  progress: number;
  state: "queued" | "uploading" | "done" | "duplicate" | "error";
  error?: string;
  file?: File;
};

type UpStore = {
  items: UpItem[];
  add: (files: File[], folder?: string) => void;
  clearDone: () => void;
};

let nextId = 1;
let running = 0;
const CONCURRENCY = 2;
let device: Promise<string> | null = null;
let bumpTimer: ReturnType<typeof setTimeout> | undefined;

export const useUploads = create<UpStore>((set, get) => {
  const patch = (id: number, p: Partial<UpItem>) => set((s) => ({ items: s.items.map((i) => (i.id === id ? { ...i, ...p } : i)) }));

  const pump = async () => {
    while (running < CONCURRENCY) {
      const it = get().items.find((i) => i.state === "queued");
      if (!it) return;
      running++;
      patch(it.id, { state: "uploading" });
      (async () => {
        try {
          device ??= browserDevice().catch((e) => {
            device = null;
            throw e;
          });
          const deviceId = await device;
          const r = await uploadFile(it.file!, { deviceId, folder: it.folder, onProgress: (f) => patch(it.id, { progress: f }) });
          patch(it.id, { state: r.error ? "error" : r.duplicate ? "duplicate" : "done", error: r.error ?? undefined, progress: 1, file: undefined });
        } catch (e) {
          patch(it.id, { state: "error", error: (e as Error).message, file: undefined });
        } finally {
          running--;
          clearTimeout(bumpTimer);
          bumpTimer = setTimeout(() => useApp.getState().bump(), 400);
          pump();
        }
      })();
    }
  };

  return {
    items: [],
    add: (files, folder) => {
      const items = files.map<UpItem>((file) => ({ id: nextId++, name: file.name, size: file.size, folder, progress: 0, state: "queued", file }));
      set((s) => ({ items: [...s.items, ...items] }));
      pump();
    },
    clearDone: () => set((s) => ({ items: s.items.filter((i) => i.state === "queued" || i.state === "uploading") })),
  };
});
