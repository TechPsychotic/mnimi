import { useEffect, useState } from "react";
import { api, thumbUrl, type Album, type Asset } from "../api";
import { PhotoGrid, useSelection } from "../components/PhotoGrid";
import { LiquidGlass } from "../glass/LiquidGlass";
import { Toolbar } from "../glass/Toolbar";
import { Icon } from "../icons";
import { useApp } from "../store";

export default function Albums() {
  const rev = useApp((s) => s.rev);
  const [albums, setAlbums] = useState<Album[] | null>(null);
  const [open, setOpen] = useState<number | null>(null);
  const [creating, setCreating] = useState(false);
  const [title, setTitle] = useState("");
  const [shared, setShared] = useState(false);

  useEffect(() => {
    api.albums().then(setAlbums);
  }, [rev]);

  if (open !== null) return <AlbumView id={open} onBack={() => setOpen(null)} />;

  const mine = albums?.filter((a) => a.mine) ?? [];
  const sharedWithMe = albums?.filter((a) => !a.mine) ?? [];

  return (
    <div className="app albums">
      <Toolbar>
        <b className="toolbar-title">Albums</b>
        <span className="spacer" />
        <button className="btn" onClick={() => setCreating((v) => !v)}>
          <Icon name="plus" size={15} /> New album
        </button>
      </Toolbar>
      <div className="app-scroll pad">
        {creating && (
          <form
            className="inline-form"
            onSubmit={async (e) => {
              e.preventDefault();
              const al = await api.createAlbum({ title, shared });
              setTitle("");
              setCreating(false);
              setAlbums((l) => [al, ...(l ?? [])]);
            }}
          >
            <input placeholder="Album title" value={title} onChange={(e) => setTitle(e.target.value)} autoFocus />
            <label className="switch">
              <input type="checkbox" checked={shared} onChange={(e) => setShared(e.target.checked)} />
              <span>Shared with everyone</span>
            </label>
            <button className="btn primary" disabled={!title.trim()}>
              Create
            </button>
          </form>
        )}
        {albums === null ? (
          <div className="grid-empty">Loading…</div>
        ) : albums.length === 0 ? (
          <div className="welcome">
            <Icon name="albums" size={40} />
            <h3>No albums yet</h3>
            <p className="muted">Select photos and choose “Add to album”. Shared albums are visible to everyone in the house; everything else stays private to you.</p>
          </div>
        ) : (
          <>
            {mine.length > 0 && <AlbumCards title="My albums" list={mine} onOpen={setOpen} />}
            {sharedWithMe.length > 0 && <AlbumCards title="Shared with me" list={sharedWithMe} onOpen={setOpen} />}
          </>
        )}
      </div>
    </div>
  );
}

function AlbumCards({ title, list, onOpen }: { title: string; list: Album[]; onOpen: (id: number) => void }) {
  return (
    <section>
      <h3 className="section-h">{title}</h3>
      <div className="album-grid">
        {list.map((a) => (
          <button key={a.id} className="album-card" onClick={() => onOpen(a.id)}>
            <span className="album-cover">
              {a.cover ? <img src={thumbUrl(a.cover)} alt="" loading="lazy" /> : <Icon name="albums" size={34} />}
              {a.shared && (
                <span className="album-shared" title="Shared with everyone">
                  <Icon name="users" size={13} />
                </span>
              )}
            </span>
            <b>{a.title}</b>
            <small className="dim">
              {a.count} item{a.count === 1 ? "" : "s"}
              {!a.mine && ` · ${a.owner}`}
            </small>
          </button>
        ))}
      </div>
    </section>
  );
}

function AlbumView({ id, onBack }: { id: number; onBack: () => void }) {
  const rev = useApp((s) => s.rev);
  const bump = useApp((s) => s.bump);
  const toast = useApp((s) => s.showToast);
  const openViewer = useApp((s) => s.openViewer);
  const [data, setData] = useState<{ album: Album; items: Asset[] } | null>(null);
  const { selected, toggle, clear } = useSelection(data?.items ?? []);

  useEffect(() => {
    api.album(id).then(setData).catch(onBack);
  }, [id, rev]); // eslint-disable-line react-hooks/exhaustive-deps

  if (!data) return <div className="grid-empty">Loading…</div>;
  const { album, items } = data;

  return (
    <div className="app albums">
      <Toolbar>
        <button className="icon-btn sm" onClick={onBack} aria-label="Back">
          <Icon name="left" size={16} />
        </button>
        <div className="toolbar-title">
          <b>{album.title}</b>
          <small className="dim">
            {album.count} items · {album.shared ? "shared with everyone" : "private"}
            {!album.mine && ` · by ${album.owner}`}
          </small>
        </div>
        <span className="spacer" />
        {album.mine && (
          <>
            <label className="switch">
              <input
                type="checkbox"
                checked={album.shared}
                onChange={async (e) => {
                  await api.patchAlbum(id, { shared: e.target.checked });
                  toast(e.target.checked ? "Album shared with everyone" : "Album is now private");
                  bump();
                }}
              />
              <span>Shared</span>
            </label>
            <button
              className="icon-btn sm danger"
              aria-label="Delete album"
              title="Delete album (photos are kept)"
              onClick={async () => {
                await api.deleteAlbum(id);
                toast("Album deleted — photos kept");
                bump();
                onBack();
              }}
            >
              <Icon name="trash" size={16} />
            </button>
          </>
        )}
      </Toolbar>
      {selected.size > 0 && (
        <LiquidGlass className="selbar" radius={26} bezel={24} refraction={34} magnify={0.03} blur={4} tint="rgba(6,9,22,0.4)">
          <button className="icon-btn sm" onClick={clear} aria-label="Clear selection">
            <Icon name="close" size={16} />
          </button>
          <b>{selected.size} selected</b>
          <span className="spacer" />
          <button
            className="btn"
            onClick={async () => {
              const r = await api.removeFromAlbum(id, [...selected]);
              toast(`Removed ${r.removed} from album`);
              clear();
              bump();
            }}
          >
            Remove from album
          </button>
        </LiquidGlass>
      )}
      <div className="app-scroll">
        <PhotoGrid
          items={items}
          grouped={false}
          onOpen={(i) => openViewer(items, i)}
          selected={selected}
          onToggleSelect={toggle}
          empty="This album is empty. Select photos in Photos and choose “Add to album”."
        />
      </div>
    </div>
  );
}
