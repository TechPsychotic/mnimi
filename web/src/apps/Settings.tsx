import { useEffect, useRef, useState } from "react";
import { Lens } from "../glass/Lens";
import { api, type Asset, type Device, type Stats, type User } from "../api";
import { Logo } from "../components/Logo";
import { PhotoGrid } from "../components/PhotoGrid";
import { Toolbar } from "../glass/Toolbar";
import { Icon } from "../icons";
import { useApp } from "../store";
import { fmtBytes, fmtDate } from "../util";
import { useWindows } from "../windows";

export default function Settings() {
  const rev = useApp((s) => s.rev);
  const me = useApp((s) => s.user)!;
  const [tab, setTab] = useState<"storage" | "devices" | "people" | "trash" | "about">("storage");
  const chipsRef = useRef<HTMLDivElement>(null);
  return (
    <div className="app settings">
      <Toolbar>
        <div className="chips" ref={chipsRef}>
          <Lens host={chipsRef} dep={tab} />
          {(["storage", "devices", "people", "trash", "about"] as const).map((t) => (
            <button key={t} data-lens-on={tab === t} className={`chip ${tab === t ? "on" : ""}`} onClick={() => setTab(t)}>
              {t === "people" ? "Users" : t[0].toUpperCase() + t.slice(1)}
            </button>
          ))}
        </div>
      </Toolbar>
      <div className="app-scroll pad">
        {tab === "storage" && <Storage rev={rev} />}
        {tab === "devices" && <Devices rev={rev} />}
        {tab === "people" && <Users me={me} />}
        {tab === "trash" && <Trash rev={rev} />}
        {tab === "about" && <About me={me} />}
      </div>
    </div>
  );
}

function Storage({ rev }: { rev: number }) {
  const [s, setS] = useState<Stats | null>(null);
  useEffect(() => {
    api.stats().then(setS);
  }, [rev]);
  if (!s) return <div className="dim">Loading…</div>;
  const used = s.server.disk_total - s.server.disk_free;
  const pct = s.server.disk_total ? (used / s.server.disk_total) * 100 : 0;
  const mine = s.mine;
  const seg = (b: number) => (s.server.disk_total ? (b / s.server.disk_total) * 100 : 0);
  return (
    <div className="stack">
      <div className="card">
        <div className="card-h">
          <Icon name="storage" /> <b>Server disk</b>
          <span className="spacer" />
          <span className="dim">
            {fmtBytes(used)} of {fmtBytes(s.server.disk_total)}
          </span>
        </div>
        <div className="meter">
          <span className="m-photo" style={{ width: `${seg(mine.photo_bytes)}%` }} />
          <span className="m-video" style={{ width: `${seg(mine.video_bytes)}%` }} />
          <span className="m-file" style={{ width: `${seg(mine.file_bytes)}%` }} />
          <span className="m-other" style={{ width: `${Math.max(0, pct - seg(mine.bytes))}%` }} />
        </div>
        <div className="legend">
          <span>
            <i className="m-photo" /> Photos {fmtBytes(mine.photo_bytes)}
          </span>
          <span>
            <i className="m-video" /> Videos {fmtBytes(mine.video_bytes)}
          </span>
          <span>
            <i className="m-file" /> Files {fmtBytes(mine.file_bytes)}
          </span>
          <span>
            <i className="m-other" /> Everything else
          </span>
          <span className="dim">{fmtBytes(s.server.disk_free)} free</span>
        </div>
      </div>
      <div className="stat-row">
        <Stat label="Photos" value={mine.photos.toLocaleString()} />
        <Stat label="Videos" value={mine.videos.toLocaleString()} />
        <Stat label="Files" value={mine.files.toLocaleString()} />
        <Stat label="Saved by dedup" value={fmtBytes(s.server.dedup_saved)} />
        <Stat label="Processing" value={s.server.pending_jobs ? `${s.server.pending_jobs} jobs` : "idle"} />
      </div>
      <p className="dim small">
        Originals are stored once per unique content (BLAKE3), so the same photo backed up from several phones costs one copy. Add a second disk for mirroring — see the roadmap.
      </p>
    </div>
  );
}

function Stat({ label, value }: { label: string; value: string }) {
  return (
    <div className="stat card">
      <small className="dim">{label}</small>
      <b>{value}</b>
    </div>
  );
}

function Devices({ rev }: { rev: number }) {
  const [d, setD] = useState<Device[] | null>(null);
  useEffect(() => {
    api.devices().then(setD);
  }, [rev]);
  if (!d) return <div className="dim">Loading…</div>;
  return (
    <div className="stack">
      {d.length === 0 && <p className="dim">No devices yet. A device registers itself the first time it uploads.</p>}
      {d.map((x) => (
        <div key={x.id} className="card row">
          <Icon name="device" size={22} />
          <div className="grow">
            <b>{x.name}</b>
            <div className="dim small">
              {x.platform} · {x.assets.toLocaleString()} items · last seen {x.last_seen ? fmtDate(x.last_seen) : "never"}
            </div>
          </div>
        </div>
      ))}
      <p className="dim small">Phone auto-backup (on home Wi-Fi) arrives with the mními mobile app — see the roadmap.</p>
    </div>
  );
}

function Users({ me }: { me: User }) {
  const [users, setUsers] = useState<User[]>([]);
  const [f, setF] = useState({ username: "", display_name: "", password: "", is_admin: false });
  const [err, setErr] = useState<string | null>(null);
  const toast = useApp((s) => s.showToast);
  const load = () => api.users().then(setUsers);
  useEffect(() => {
    load();
  }, []);
  return (
    <div className="stack">
      {users.map((u) => (
        <div key={u.id} className="card row">
          <span className="avatar">{u.display_name[0]?.toUpperCase()}</span>
          <div className="grow">
            <b>{u.display_name}</b>
            <div className="dim small">
              @{u.username}
              {u.is_admin ? " · admin" : ""}
              {u.id === me.id ? " · you" : ""}
            </div>
          </div>
        </div>
      ))}
      {me.is_admin && (
        <form
          className="card stack"
          onSubmit={async (e) => {
            e.preventDefault();
            setErr(null);
            try {
              await api.createUser(f);
              toast(`Added ${f.display_name || f.username}`);
              setF({ username: "", display_name: "", password: "", is_admin: false });
              load();
            } catch (e) {
              setErr((e as Error).message);
            }
          }}
        >
          <b>Add a family member</b>
          <p className="dim small">Each person's backup is private to them. Share through shared albums.</p>
          <div className="row wrap">
            <input placeholder="Name" value={f.display_name} onChange={(e) => setF({ ...f, display_name: e.target.value })} />
            <input placeholder="Username" value={f.username} onChange={(e) => setF({ ...f, username: e.target.value })} autoCapitalize="none" required />
            <input placeholder="Password" type="password" value={f.password} onChange={(e) => setF({ ...f, password: e.target.value })} minLength={6} required />
          </div>
          <label className="switch">
            <input type="checkbox" checked={f.is_admin} onChange={(e) => setF({ ...f, is_admin: e.target.checked })} />
            <span>Admin</span>
          </label>
          {err && <div className="auth-err">{err}</div>}
          <div>
            <button className="btn primary">Add user</button>
          </div>
        </form>
      )}
    </div>
  );
}

function Trash({ rev }: { rev: number }) {
  const [items, setItems] = useState<Asset[] | null>(null);
  const bump = useApp((s) => s.bump);
  const toast = useApp((s) => s.showToast);
  useEffect(() => {
    api.trashList().then(setItems);
  }, [rev]);
  if (!items) return <div className="dim">Loading…</div>;
  return (
    <div className="stack">
      <p className="dim small">Items in trash are hidden everywhere. Restore by tapping an item.</p>
      <PhotoGrid
        items={items}
        grouped={false}
        rowHeight={110}
        onOpen={async (i) => {
          await api.restore(items[i].id);
          toast(`Restored ${items[i].filename}`);
          bump();
        }}
        empty="Trash is empty."
      />
    </div>
  );
}

function About({ me }: { me: User }) {
  const setUser = useApp((s) => s.setUser);
  const reset = useWindows((s) => s.reset);
  return (
    <div className="stack about">
      <div className="row">
        <Logo size={64} tile />
        <div>
          <h2 style={{ margin: 0 }}>mními</h2>
          <div className="dim">Your photos and files, on your own network.</div>
        </div>
      </div>
      <div className="card row">
        <span className="avatar">{me.display_name[0]?.toUpperCase()}</span>
        <div className="grow">
          <b>{me.display_name}</b>
          <div className="dim small">@{me.username}</div>
        </div>
        <button
          className="btn"
          onClick={async () => {
            await api.logout();
            setUser(null);
          }}
        >
          <Icon name="logout" size={15} /> Sign out
        </button>
      </div>
      <div>
        <button className="btn" onClick={reset}>
          Reset window layout
        </button>
      </div>
    </div>
  );
}
