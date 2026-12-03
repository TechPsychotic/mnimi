import { useEffect, useRef, useState } from "react";
import { Lens } from "../glass/Lens";
import { api, type Asset, type Device, type Imports, type Stats, type User } from "../api";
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
  const [tab, setTab] = useState<"storage" | "import" | "devices" | "people" | "trash" | "about">("storage");
  const chipsRef = useRef<HTMLDivElement>(null);
  return (
    <div className="app settings">
      <Toolbar>
        <div className="chips" ref={chipsRef}>
          <Lens host={chipsRef} dep={tab} />
          {(["storage", "import", "devices", "people", "trash", "about"] as const).map((t) => (
            <button key={t} data-lens-on={tab === t} className={`chip ${tab === t ? "on" : ""}`} onClick={() => setTab(t)}>
              {t === "people" ? "Users" : t[0].toUpperCase() + t.slice(1)}
            </button>
          ))}
        </div>
      </Toolbar>
      <div className="app-scroll pad">
        {tab === "storage" && <Storage rev={rev} />}
        {tab === "import" && <ImportTakeout />}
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

/** Google Takeout → mními. The zips are read in place on the server. */
function ImportTakeout() {
  const [data, setData] = useState<Imports | null>(null);
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [tz, setTz] = useState("local");
  const [err, setErr] = useState<string | null>(null);
  const bump = useApp((s) => s.bump);
  const running = !!data?.state?.running;

  useEffect(() => {
    let dead = false;
    let t: ReturnType<typeof setTimeout>;
    const load = () =>
      api
        .imports()
        .then((d) => {
          if (dead) return;
          setData(d);
          if (d.state?.running) t = setTimeout(load, 1500);
          else if (d.state?.report?.finished_at) bump();
        })
        .catch((e) => setErr(e.message));
    load();
    return () => {
      dead = true;
      clearTimeout(t);
    };
  }, [running]); // eslint-disable-line react-hooks/exhaustive-deps

  if (!data) return <div className="dim">Loading…</div>;
  const r = data.state?.report;
  const pct = r && r.entries_total ? Math.round((r.entries_done / r.entries_total) * 100) : 0;
  const zipsSize = data.items.filter((i) => picked.has(i.name)).reduce((a, i) => a + i.size, 0);

  return (
    <div className="stack">
      <div className="card stack">
        <div className="card-h" style={{ marginBottom: 0 }}>
          <Icon name="download" /> <b>Move your Google Photos & Drive here</b>
        </div>
        <ol className="steps">
          <li>
            Export at <a href="https://takeout.google.com" target="_blank" rel="noreferrer">takeout.google.com</a> — choose Google Photos (and Drive), .zip, 50 GB parts.
          </li>
          <li>
            Copy the <code>takeout-*.zip</code> files (no need to unzip) into your import folder on the server:
            <div className="mono small path">{data.folder}</div>
          </li>
          <li>Pick them below and start. Dates, places, captions, favourites, people and albums come along; re-running is safe.</li>
        </ol>
      </div>

      {data.items.length === 0 ? (
        <p className="dim small">Nothing in the import folder yet.</p>
      ) : (
        <div className="card stack">
          {data.items.map((i) => (
            <label key={i.name} className="row import-item">
              <input
                type="checkbox"
                disabled={running}
                checked={picked.has(i.name)}
                onChange={(e) => {
                  const n = new Set(picked);
                  if (e.target.checked) n.add(i.name);
                  else n.delete(i.name);
                  setPicked(n);
                }}
              />
              <Icon name={i.kind === "zip" ? "file" : "folder"} size={16} />
              <span className="grow">{i.name}</span>
              <span className="dim small">{i.kind === "zip" ? fmtBytes(i.size) : "folder"}</span>
            </label>
          ))}
          <div className="row wrap">
            <label className="row small dim">
              Time zone for photos without EXIF dates
              <select value={tz} onChange={(e) => setTz(e.target.value)} disabled={running}>
                <option value="local">Server's zone</option>
                <option value="+05:30">IST (+05:30)</option>
                <option value="UTC">UTC</option>
                <option value="+00:00">GMT (+00:00)</option>
                <option value="-05:00">US Eastern (−05:00)</option>
                <option value="-08:00">US Pacific (−08:00)</option>
                <option value="+01:00">CET (+01:00)</option>
              </select>
            </label>
            <span className="spacer" />
            <button
              className="btn primary"
              disabled={running || picked.size === 0}
              onClick={async () => {
                setErr(null);
                try {
                  await api.importTakeout([...picked], tz);
                  setData(await api.imports());
                } catch (e) {
                  setErr((e as Error).message);
                }
              }}
            >
              {running ? "Importing…" : `Import ${picked.size || ""}${zipsSize ? ` (${fmtBytes(zipsSize)})` : ""}`}
            </button>
          </div>
          {err && <div className="auth-err">{err}</div>}
        </div>
      )}

      {data.state && (
        <div className="card stack">
          <div className="card-h" style={{ marginBottom: 0 }}>
            <b>{running ? "Importing" : data.state.error ? "Import failed" : "Last import"}</b>
            <span className="spacer" />
            <span className="dim small">{data.state.inputs.join(", ")}</span>
          </div>
          {running && (
            <div className="meter">
              <span className="m-photo" style={{ width: `${pct}%` }} />
            </div>
          )}
          {data.state.error && <div className="auth-err">{data.state.error}</div>}
          {r && (
            <div className="stat-row">
              <Stat label="Photos & videos" value={`${r.media_new.toLocaleString()} new`} />
              <Stat label="Already here" value={(r.media_duplicate + r.files_duplicate).toLocaleString()} />
              <Stat label="Drive files" value={r.files_new.toLocaleString()} />
              <Stat label="Albums" value={`${r.albums_created} new`} />
              <Stat label="Metadata matched" value={(r.sidecars_matched + (r.resolved_from_earlier ?? 0)).toLocaleString()} />
              {!running && <Stat label="Waiting for metadata" value={r.media_unmatched.toLocaleString()} />}
            </div>
          )}
          {r && !running && (r.media_unmatched > 0 || r.sidecars_orphan > 0 || r.errors.length > 0) && (
            <details className="small">
              <summary className="dim">
                {r.media_unmatched} waiting for metadata · {r.sidecars_orphan} unused metadata files · {r.errors.length} errors
              </summary>
              <div className="dim">
                Across all your imports so far. If you import a few parts at a time, these usually settle once the
                remaining parts are in.
              </div>
              <div className="mono small dim report-list">
                {[...r.errors, ...r.unmatched_examples.map((x) => `waiting: ${x}`), ...r.orphan_examples.map((x) => `unused: ${x}`)].map((x, i) => (
                  <div key={i}>{x}</div>
                ))}
              </div>
              {r.report_path && <div className="dim">Full report: <code>{r.report_path}</code></div>}
            </details>
          )}
        </div>
      )}
    </div>
  );
}
