import { useEffect, useState } from "react";
import { api, thumbUrl, type Album } from "../api";
import { LiquidGlass } from "../glass/LiquidGlass";
import { Icon } from "../icons";
import { useApp } from "../store";

/** Modal: add the given assets to an existing or new album. */
export function AlbumPicker({ ids, onClose, onDone }: { ids: number[]; onClose: () => void; onDone?: () => void }) {
  const [albums, setAlbums] = useState<Album[] | null>(null);
  const [title, setTitle] = useState("");
  const [shared, setShared] = useState(false);
  const toast = useApp((s) => s.showToast);
  const bump = useApp((s) => s.bump);

  useEffect(() => {
    api.albums().then((l) => setAlbums(l.filter((a) => a.mine || a.shared)));
  }, []);

  const finish = (msg: string) => {
    toast(msg);
    bump();
    onDone?.();
    onClose();
  };

  return (
    <div className="modal-back" onClick={onClose}>
      <LiquidGlass className="modal" radius={30} bezel={22} refraction={22} blur={24} fill="rgba(7,10,24,0.6)" tint="rgba(255,255,255,0.015)" onClick={(e) => e.stopPropagation()}>
        <div className="modal-h">
          <b>Add {ids.length} item{ids.length > 1 ? "s" : ""} to album</b>
          <button className="icon-btn sm" onClick={onClose} aria-label="Close">
            <Icon name="close" size={16} />
          </button>
        </div>
        <form
          className="picker-new"
          onSubmit={async (e) => {
            e.preventDefault();
            if (!title.trim()) return;
            const al = await api.createAlbum({ title, shared, asset_ids: ids });
            finish(`Created “${al.title}”`);
          }}
        >
          <input placeholder="New album title" value={title} onChange={(e) => setTitle(e.target.value)} autoFocus />
          <label className="switch">
            <input type="checkbox" checked={shared} onChange={(e) => setShared(e.target.checked)} />
            <span>Shared with everyone</span>
          </label>
          <button className="btn primary" disabled={!title.trim()}>
            Create
          </button>
        </form>
        <div className="picker-list">
          {albums === null && <div className="dim">Loading…</div>}
          {albums?.map((al) => (
            <button
              key={al.id}
              className="picker-item"
              onClick={async () => {
                const r = await api.addToAlbum(al.id, ids);
                finish(`Added ${r.added} to “${al.title}”`);
              }}
            >
              <span className="picker-cover">{al.cover ? <img src={thumbUrl(al.cover)} alt="" /> : <Icon name="albums" />}</span>
              <span className="picker-t">
                <b>{al.title}</b>
                <small className="dim">
                  {al.count} items{al.shared ? " · shared" : ""}
                  {!al.mine ? ` · by ${al.owner}` : ""}
                </small>
              </span>
            </button>
          ))}
        </div>
      </LiquidGlass>
    </div>
  );
}
