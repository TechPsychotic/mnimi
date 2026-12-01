import { useEffect, useState } from "react";
import { api, originalUrl, thumbUrl, type Asset } from "../api";
import { LiquidGlass } from "../glass/LiquidGlass";
import { Icon } from "../icons";
import { useApp } from "../store";
import { fmtBytes, fmtDuration, fmtFull, SOURCE_LABEL } from "../util";
import { AlbumPicker } from "./AlbumPicker";

export function Viewer() {
  const viewer = useApp((s) => s.viewer);
  const close = useApp((s) => s.closeViewer);
  const step = useApp((s) => s.stepViewer);
  const patch = useApp((s) => s.patchInViewer);
  const bump = useApp((s) => s.bump);
  const toast = useApp((s) => s.showToast);
  const me = useApp((s) => s.user);
  const [info, setInfo] = useState(() => window.innerWidth > 1100);
  const [albums, setAlbums] = useState<{ id: number; title: string }[]>([]);
  const [people, setPeople] = useState<string[]>([]);
  const [picker, setPicker] = useState(false);
  const [full, setFull] = useState(false);

  const a: Asset | undefined = viewer ? viewer.list[viewer.index] : undefined;

  useEffect(() => {
    if (!a) return;
    setFull(false);
    api.view(a.id).catch(() => {});
    api
      .asset(a.id)
      .then((r) => {
        setAlbums(r.albums);
        setPeople(r.people);
      })
      .catch(() => {
        setAlbums([]);
        setPeople([]);
      });
  }, [a?.id]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    if (!viewer) return;
    const k = (e: KeyboardEvent) => {
      if ((e.target as HTMLElement).tagName === "INPUT") return;
      if (e.key === "Escape") close();
      else if (e.key === "ArrowLeft") step(-1);
      else if (e.key === "ArrowRight") step(1);
      else if (e.key === "i") setInfo((v) => !v);
    };
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  }, [viewer, close, step]);

  // Touch swipe between items, swipe down to close.
  const [touch, setTouch] = useState<{ x: number; y: number } | null>(null);

  if (!viewer || !a) return null;
  const mine = a.owner_id === me?.id;

  const fav = async () => {
    const r = await api.patchAsset(a.id, { favorite: !a.favorite });
    patch(r);
    bump();
  };
  const del = async () => {
    await api.trash(a.id);
    toast("Moved to trash");
    bump();
    if (viewer.list.length <= 1) close();
    else {
      useApp.setState({ viewer: { list: viewer.list.filter((x) => x.id !== a.id), index: Math.min(viewer.index, viewer.list.length - 2) } });
    }
  };

  const camera = [a.camera_make, a.camera_model].filter(Boolean).join(" ");
  // Pre-fetch neighbours.
  const prev = viewer.list[viewer.index - 1];
  const next = viewer.list[viewer.index + 1];

  return (
    <div className="viewer" role="dialog" aria-label={a.filename}>
      <div
        className="viewer-stage"
        onClick={(e) => e.target === e.currentTarget && close()}
        onTouchStart={(e) => setTouch({ x: e.touches[0].clientX, y: e.touches[0].clientY })}
        onTouchEnd={(e) => {
          if (!touch) return;
          const dx = e.changedTouches[0].clientX - touch.x;
          const dy = e.changedTouches[0].clientY - touch.y;
          if (Math.abs(dx) > 60 && Math.abs(dx) > Math.abs(dy)) step(dx < 0 ? 1 : -1);
          else if (dy > 90) close();
          setTouch(null);
        }}
      >
        {a.media === "video" ? (
          <video key={a.id} src={originalUrl(a.id)} poster={thumbUrl(a.id, "lg")} controls autoPlay playsInline className="viewer-media" />
        ) : (
          <>
            <img key={`lg${a.id}`} src={thumbUrl(a.id, "lg")} className="viewer-media" alt={a.filename} onDoubleClick={() => setFull(true)} />
            {full && <img key={`o${a.id}`} src={originalUrl(a.id)} className="viewer-media viewer-orig" alt="" />}
          </>
        )}
        {prev && <link rel="prefetch" href={thumbUrl(prev.id, "lg")} />}
        {next && <link rel="prefetch" href={thumbUrl(next.id, "lg")} />}
        {viewer.index > 0 && (
          <LiquidGlass as="button" className="viewer-nav left round" radius={24} bezel={24} refraction={34} magnify={0.06} blur={0.5} onClick={() => step(-1)} aria-label="Previous">
            <Icon name="left" size={20} />
          </LiquidGlass>
        )}
        {viewer.index < viewer.list.length - 1 && (
          <LiquidGlass as="button" className="viewer-nav right round" radius={24} bezel={24} refraction={34} magnify={0.06} blur={0.5} onClick={() => step(1)} aria-label="Next">
            <Icon name="right" size={20} />
          </LiquidGlass>
        )}
      </div>

      <div className="viewer-top">
        <LiquidGlass as="button" className="round" radius={24} bezel={24} refraction={34} magnify={0.06} blur={0.5} onClick={close} aria-label="Close">
          <Icon name="close" size={18} />
        </LiquidGlass>
        <LiquidGlass className="viewer-title" radius={24} bezel={22} refraction={30} magnify={0.03} blur={4} tint="rgba(6,9,22,0.3)">
          <b>{fmtFull(a.taken_at)}</b>
          <span className="muted">{a.filename}</span>
        </LiquidGlass>
        <span className="spacer" />
        <LiquidGlass className="viewer-pill" radius={24} bezel={24} refraction={34} magnify={0.06} blur={0.5} tint="rgba(10,10,14,0.12)">
          {mine && (
            <button className={`icon-btn ${a.favorite ? "fav" : ""}`} onClick={fav} aria-label="Favourite">
              <Icon name="heart" fill={a.favorite} />
            </button>
          )}
          {mine && (
            <button className="icon-btn" onClick={() => setPicker(true)} aria-label="Add to album">
              <Icon name="albums" />
            </button>
          )}
          <a className="icon-btn" href={originalUrl(a.id, true)} aria-label="Download">
            <Icon name="download" />
          </a>
          <button className={`icon-btn ${info ? "on" : ""}`} onClick={() => setInfo((v) => !v)} aria-label="Info">
            <Icon name="info" />
          </button>
          {mine && (
            <button className="icon-btn danger" onClick={del} aria-label="Delete">
              <Icon name="trash" />
            </button>
          )}
        </LiquidGlass>
      </div>

      {info && (
        <LiquidGlass as="aside" className="viewer-info" radius={26} bezel={20} refraction={20} blur={22} fill="rgba(7,10,24,0.55)" tint="rgba(255,255,255,0.015)">
          <h4>Details</h4>
          <dl>
            {a.description && (
              <>
                <dt>Caption</dt>
                <dd>{a.description}</dd>
              </>
            )}
            {people.length > 0 && (
              <>
                <dt>People</dt>
                <dd>
                  {people.map((p) => (
                    <span key={p} className="chip static">
                      {p}
                    </span>
                  ))}
                </dd>
              </>
            )}
            <dt>Taken</dt>
            <dd>
              {fmtFull(a.taken_at)}
              <small className="dim"> · from {a.taken_src}</small>
            </dd>
            <dt>File</dt>
            <dd>
              {a.filename}
              <small className="dim">
                {" "}
                · {fmtBytes(a.size)}
                {a.width ? ` · ${a.width}×${a.height}` : ""}
                {a.duration ? ` · ${fmtDuration(a.duration)}` : ""}
              </small>
            </dd>
            {camera && (
              <>
                <dt>Camera</dt>
                <dd>{camera}</dd>
              </>
            )}
            <dt>Source</dt>
            <dd>
              <span className="chip static">{SOURCE_LABEL[a.source_kind]}</span>
              {a.device && <span className="chip static">{a.device}</span>}
              {a.source_path && <div className="dim mono small">{a.source_path}</div>}
            </dd>
            {a.lat != null && a.lon != null && (
              <>
                <dt>Location</dt>
                <dd>
                  <a href={`https://www.openstreetmap.org/?mlat=${a.lat}&mlon=${a.lon}#map=15/${a.lat}/${a.lon}`} target="_blank" rel="noreferrer">
                    {a.lat.toFixed(5)}, {a.lon.toFixed(5)}
                  </a>
                </dd>
              </>
            )}
            {!mine && (
              <>
                <dt>Shared by</dt>
                <dd>{a.owner}</dd>
              </>
            )}
            {albums.length > 0 && (
              <>
                <dt>Albums</dt>
                <dd>
                  {albums.map((al) => (
                    <span key={al.id} className="chip static">
                      {al.title}
                    </span>
                  ))}
                </dd>
              </>
            )}
          </dl>
        </LiquidGlass>
      )}
      {picker && (
        <AlbumPicker
          ids={[a.id]}
          onClose={() => setPicker(false)}
          onDone={() => api.asset(a.id).then((r) => setAlbums(r.albums))}
        />
      )}
    </div>
  );
}
