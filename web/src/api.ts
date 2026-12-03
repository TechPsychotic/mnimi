// Thin typed client for the mními server API.

export type User = { id: number; username: string; display_name: string; is_admin: boolean };

export type Asset = {
  id: number;
  hash: string;
  media: "photo" | "video" | "file";
  mime: string;
  size: number;
  filename: string;
  folder: string | null;
  source_path: string | null;
  source_kind: SourceKind;
  device: string | null;
  taken_at: number; // wall clock encoded as UTC seconds
  taken_src: string;
  uploaded_at: number;
  width: number | null;
  height: number | null;
  duration: number | null;
  camera_make: string | null;
  camera_model: string | null;
  lat: number | null;
  lon: number | null;
  favorite: boolean;
  views: number;
  owner_id: number;
  owner: string;
  trashed_at: number | null;
  description: string | null;
};

export type SourceKind = "camera" | "screenshot" | "download" | "messaging" | "scan" | "edited" | "other";

export type Album = {
  id: number;
  title: string;
  description: string | null;
  owner_id: number;
  owner: string;
  shared: boolean;
  created_at: number;
  count: number;
  cover: number | null;
  mine: boolean;
};

export type Status = { name: string; version: string; needs_setup: boolean; user: User | null };
export type Page = { items: Asset[]; next: string | null };
export type Facet = { key: string | null; label?: string; count: number };
export type Facets = {
  sources: Facet[];
  media: Facet[];
  years: Facet[];
  cameras: Facet[];
  devices: Facet[];
  favorites: number;
  with_location: number;
};
export type Stats = {
  mine: { photos: number; videos: number; files: number; bytes: number; photo_bytes: number; video_bytes: number; file_bytes: number; trashed: number };
  server: { blobs: number; stored_bytes: number; logical_bytes: number; dedup_saved: number; pending_jobs: number; disk_total: number; disk_free: number };
};
export type Device = { id: string; name: string; platform: string; created_at: number; last_seen: number | null; assets: number };
export type TakeoutReport = {
  media_new: number;
  media_duplicate: number;
  files_new: number;
  files_duplicate: number;
  sidecars_matched: number;
  resolved_from_earlier?: number;
  matched_by: Record<string, number>;
  media_unmatched: number;
  unmatched_examples: string[];
  sidecars_orphan: number;
  orphan_examples: string[];
  albums_created: number;
  album_links: number;
  skipped_trashed: number;
  skipped_other: number;
  errors: string[];
  entries_total: number;
  entries_done: number;
  started_at: number;
  finished_at: number | null;
  report_path: string | null;
};
export type ImportState = { running: boolean; inputs: string[]; report: TakeoutReport | null; error: string | null };
export type Imports = { folder: string; items: { name: string; kind: "zip" | "folder"; size: number }[]; state: ImportState | null };
export type FolderListing = { folder: string; folders: { name: string; count: number }[]; files: Asset[] };

export class ApiError extends Error {
  constructor(public status: number, msg: string) {
    super(msg);
  }
}

let onUnauthorized: () => void = () => {};
export function setUnauthorizedHandler(f: () => void) {
  onUnauthorized = f;
}

async function req<T>(method: string, path: string, body?: unknown): Promise<T> {
  const r = await fetch(`/api${path}`, {
    method,
    credentials: "same-origin",
    headers: body !== undefined ? { "content-type": "application/json" } : undefined,
    body: body !== undefined ? JSON.stringify(body) : undefined,
  });
  if (!r.ok) {
    let msg = r.statusText;
    try {
      msg = (await r.json()).error ?? msg;
    } catch {
      /* not json */
    }
    if (r.status === 401 && !path.startsWith("/auth")) onUnauthorized();
    throw new ApiError(r.status, msg);
  }
  if (r.status === 204) return undefined as T;
  return r.json();
}

const qs = (o: Record<string, unknown>) => {
  const p = new URLSearchParams();
  for (const [k, v] of Object.entries(o)) if (v !== undefined && v !== null && v !== "") p.set(k, String(v));
  const s = p.toString();
  return s ? `?${s}` : "";
};

export type TimelineQuery = {
  media?: "photo" | "video";
  source?: SourceKind;
  device?: string;
  year?: number;
  favorite?: boolean;
  q?: string;
  sort?: "date" | "size" | "views";
  before?: string;
  limit?: number;
};

export const api = {
  status: () => req<Status>("GET", "/status"),
  setup: (b: { username: string; password: string; display_name: string }) => req<{ user: User }>("POST", "/setup", b),
  login: (username: string, password: string) => req<{ user: User }>("POST", "/auth/login", { username, password }),
  logout: () => req<void>("POST", "/auth/logout"),
  users: () => req<User[]>("GET", "/users"),
  createUser: (b: { username: string; password: string; display_name: string; is_admin: boolean }) => req<User>("POST", "/users", b),
  devices: () => req<Device[]>("GET", "/devices"),
  registerDevice: (b: { name: string; platform: string; id?: string }) => req<{ id: string }>("POST", "/devices", b),
  timeline: (q: TimelineQuery) => req<Page>("GET", `/timeline${qs(q)}`),
  facets: () => req<Facets>("GET", "/facets"),
  stats: () => req<Stats>("GET", "/stats"),
  asset: (id: number) => req<{ asset: Asset; albums: { id: number; title: string }[]; people: string[]; mine: boolean }>("GET", `/assets/${id}`),
  imports: () => req<Imports>("GET", "/imports"),
  importTakeout: (names: string[], tz: string) => req<{ started: boolean }>("POST", "/imports/takeout", { names, tz }),
  patchAsset: (id: number, b: Partial<{ favorite: boolean; filename: string; folder: string }>) => req<Asset>("PATCH", `/assets/${id}`, b),
  trash: (id: number) => req<void>("DELETE", `/assets/${id}`),
  restore: (id: number) => req<void>("POST", `/assets/${id}/restore`),
  trashList: () => req<Asset[]>("GET", "/trash"),
  view: (id: number) => req<void>("POST", `/assets/${id}/view`),
  files: (folder: string) => req<FolderListing>("GET", `/files${qs({ folder })}`),
  mkdir: (path: string) => req<{ path: string }>("POST", "/folders", { path }),
  albums: () => req<Album[]>("GET", "/albums"),
  album: (id: number) => req<{ album: Album; items: Asset[] }>("GET", `/albums/${id}`),
  createAlbum: (b: { title: string; shared: boolean; asset_ids?: number[] }) => req<Album>("POST", "/albums", b),
  patchAlbum: (id: number, b: Partial<{ title: string; shared: boolean; cover: number }>) => req<{ album: Album }>("PATCH", `/albums/${id}`, b),
  deleteAlbum: (id: number) => req<void>("DELETE", `/albums/${id}`),
  addToAlbum: (id: number, asset_ids: number[]) => req<{ added: number }>("POST", `/albums/${id}/assets`, { asset_ids }),
  removeFromAlbum: (id: number, asset_ids: number[]) => req<{ removed: number }>("DELETE", `/albums/${id}/assets`, { asset_ids }),
};

export const thumbUrl = (id: number, size: "sm" | "lg" = "sm") => `/api/assets/${id}/thumb?size=${size}`;
export const originalUrl = (id: number, download = false) => `/api/assets/${id}/original${download ? "?download=true" : ""}`;

// ── uploads ──

const DEVICE_KEY = "mnimi.device";

/** This browser as a registered device (provenance for its uploads). */
export async function browserDevice(): Promise<string> {
  const saved = localStorage.getItem(DEVICE_KEY);
  const ua = navigator.userAgent;
  const platform = /Android/i.test(ua) ? "android" : /iPhone|iPad/i.test(ua) ? "ios" : /Mac/i.test(ua) ? "macos" : /Windows/i.test(ua) ? "windows" : /Linux/i.test(ua) ? "linux" : "web";
  const browser = /Edg\//.test(ua) ? "Edge" : /Firefox\//.test(ua) ? "Firefox" : /Chrome\//.test(ua) ? "Chrome" : /Safari\//.test(ua) ? "Safari" : "Browser";
  const name = `${browser} on ${platform === "macos" ? "macOS" : platform[0].toUpperCase() + platform.slice(1)}`;
  const { id } = await api.registerDevice({ name, platform, id: saved ?? undefined });
  localStorage.setItem(DEVICE_KEY, id);
  return id;
}

export type UploadResult = { filename: string; asset_id: number | null; duplicate: boolean; error: string | null };

/** Upload one file with progress. `folder` puts it in Files too. */
export function uploadFile(
  file: File,
  opts: { deviceId?: string; folder?: string; sourcePath?: string; onProgress?: (f: number) => void; signal?: AbortSignal },
): Promise<UploadResult> {
  return new Promise((resolve, reject) => {
    const fd = new FormData();
    if (opts.deviceId) fd.append("device_id", opts.deviceId);
    if (opts.folder) fd.append("folder", opts.folder);
    // Directory uploads carry a relative path; it helps classify the source.
    const rel = (file as File & { webkitRelativePath?: string }).webkitRelativePath;
    const src = opts.sourcePath ?? (rel ? rel.split("/").slice(0, -1).join("/") : "");
    if (src) fd.append("source_path", src);
    fd.append("mtime", String(file.lastModified));
    fd.append("tz_offset", String(-new Date().getTimezoneOffset()));
    fd.append("file", file, file.name);
    const xhr = new XMLHttpRequest();
    xhr.open("POST", "/api/upload");
    xhr.upload.onprogress = (e) => e.lengthComputable && opts.onProgress?.(e.loaded / e.total);
    xhr.onload = () => {
      if (xhr.status >= 200 && xhr.status < 300) {
        const r = JSON.parse(xhr.responseText) as UploadResult[];
        resolve(r[0]);
      } else {
        let msg = xhr.statusText;
        try {
          msg = JSON.parse(xhr.responseText).error;
        } catch {
          /* */
        }
        reject(new ApiError(xhr.status, msg));
      }
    };
    xhr.onerror = () => reject(new ApiError(0, "network error"));
    opts.signal?.addEventListener("abort", () => xhr.abort());
    xhr.send(fd);
  });
}
