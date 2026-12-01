import { useEffect, useRef, useState } from "react";
import { api, originalUrl, thumbUrl, type Asset, type FolderListing } from "../api";
import { Toolbar } from "../glass/Toolbar";
import { Icon } from "../icons";
import { useApp } from "../store";
import { useUploads } from "../uploads";
import { fileKind, fmtBytes, fmtDate } from "../util";

const KIND_ICON: Record<string, string> = { image: "photos", video: "video" };

export default function Files() {
  const rev = useApp((s) => s.rev);
  const bump = useApp((s) => s.bump);
  const toast = useApp((s) => s.showToast);
  const openViewer = useApp((s) => s.openViewer);
  const addUploads = useUploads((s) => s.add);
  const [folder, setFolder] = useState("/");
  const [data, setData] = useState<FolderListing | null>(null);
  const [view, setView] = useState<"list" | "grid">(() => (localStorage.getItem("mnimi.files.view") as "list" | "grid") ?? "list");
  const [drag, setDrag] = useState(false);
  const [naming, setNaming] = useState<string | null>(null);
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    api.files(folder).then(setData).catch(() => setData({ folder, folders: [], files: [] }));
  }, [folder, rev]);
  useEffect(() => localStorage.setItem("mnimi.files.view", view), [view]);

  const crumbs = folder === "/" ? [] : folder.slice(1).split("/");
  const go = (i: number) => setFolder(i < 0 ? "/" : "/" + crumbs.slice(0, i + 1).join("/"));
  const sub = (name: string) => (folder === "/" ? `/${name}` : `${folder}/${name}`);

  const openFile = (a: Asset) => {
    if (a.media !== "file") {
      const media = data!.files.filter((f) => f.media !== "file");
      openViewer(media, media.findIndex((m) => m.id === a.id));
    } else window.open(originalUrl(a.id), "_blank");
  };

  return (
    <div
      className={`app files ${drag ? "dragging" : ""}`}
      onDragOver={(e) => {
        if (e.dataTransfer.types.includes("Files")) {
          e.preventDefault();
          e.stopPropagation();
          setDrag(true);
        }
      }}
      onDragLeave={() => setDrag(false)}
      onDrop={(e) => {
        e.preventDefault();
        e.stopPropagation();
        setDrag(false);
        const files = [...e.dataTransfer.files];
        if (files.length) {
          addUploads(files, folder);
          toast(`Uploading ${files.length} to ${folder}`);
        }
      }}
    >
      <Toolbar>
        <nav className="crumbs">
          <button className="crumb" onClick={() => go(-1)}>
            <Icon name="storage" size={15} /> My files
          </button>
          {crumbs.map((c, i) => (
            <span key={i}>
              <span className="dim">/</span>
              <button className="crumb" onClick={() => go(i)}>
                {c}
              </button>
            </span>
          ))}
        </nav>
        <span className="spacer" />
        <button className="icon-btn sm" title={view === "list" ? "Grid view" : "List view"} onClick={() => setView(view === "list" ? "grid" : "list")}>
          <Icon name={view === "list" ? "photos" : "more"} size={16} />
        </button>
        {naming === null ? (
          <button className="btn" onClick={() => setNaming("")}>
            <Icon name="folderPlus" size={15} /> Folder
          </button>
        ) : (
          <form
            className="row"
            onSubmit={async (e) => {
              e.preventDefault();
              const name = naming.trim().replace(/\//g, "");
              if (name) {
                await api.mkdir(sub(name));
                bump();
              }
              setNaming(null);
            }}
          >
            <input autoFocus placeholder="Folder name" value={naming} onChange={(e) => setNaming(e.target.value)} onKeyDown={(e) => e.key === "Escape" && setNaming(null)} onBlur={() => !naming.trim() && setNaming(null)} style={{ width: 150, padding: "6px 10px" }} />
            <button className="btn">Create</button>
          </form>
        )}
        <button className="btn primary" onClick={() => input.current?.click()}>
          <Icon name="upload" size={15} /> Upload
        </button>
        <input
          ref={input}
          type="file"
          multiple
          hidden
          onChange={(e) => {
            const files = [...(e.target.files ?? [])];
            if (files.length) addUploads(files, folder);
            e.target.value = "";
          }}
        />
      </Toolbar>
      <div className="app-scroll">
        {!data ? (
          <div className="grid-empty">Loading…</div>
        ) : data.folders.length + data.files.length === 0 ? (
          <div className="welcome">
            <Icon name="folder" size={40} />
            <h3>{folder === "/" ? "Your drive is empty" : "Empty folder"}</h3>
            <p className="muted">Drag files here or press Upload. Photos you upload here also appear in Photos.</p>
          </div>
        ) : (
          <div className={`flist ${view}`}>
            {data.folders.map((f) => (
              <button key={f.name} className="frow" onDoubleClick={() => setFolder(sub(f.name))} onClick={(e) => e.detail === 1 && "ontouchstart" in window && setFolder(sub(f.name))}>
                <span className="ficon folder">
                  <Icon name="folder" size={view === "grid" ? 34 : 18} />
                </span>
                <span className="fname">{f.name}</span>
                <span className="fmeta dim">{f.count ? `${f.count} items` : "—"}</span>
                <span className="fmeta dim" />
              </button>
            ))}
            {data.files.map((a) => {
              const k = fileKind(a);
              return (
                <button key={a.id} className="frow" onDoubleClick={() => openFile(a)} onClick={(e) => e.detail === 1 && "ontouchstart" in window && openFile(a)}>
                  <span className={`ficon ${k}`}>
                    {a.media !== "file" && view === "grid" ? (
                      <img src={thumbUrl(a.id)} alt="" loading="lazy" />
                    ) : (
                      <Icon name={KIND_ICON[k] ?? "file"} size={view === "grid" ? 34 : 18} />
                    )}
                    {view === "list" && a.media === "file" && <em>{a.filename.split(".").pop()?.slice(0, 4)}</em>}
                  </span>
                  <span className="fname" title={a.filename}>
                    {a.filename}
                  </span>
                  <span className="fmeta dim">{fmtBytes(a.size)}</span>
                  <span className="fmeta dim">{fmtDate(a.uploaded_at)}</span>
                  <span className="factions">
                    <a className="icon-btn xs" href={originalUrl(a.id, true)} onClick={(e) => e.stopPropagation()} title="Download">
                      <Icon name="download" size={14} />
                    </a>
                    <span
                      role="button"
                      className="icon-btn xs danger"
                      title="Move to trash"
                      onClick={async (e) => {
                        e.stopPropagation();
                        await api.trash(a.id);
                        toast(`“${a.filename}” moved to trash`);
                        bump();
                      }}
                    >
                      <Icon name="trash" size={14} />
                    </span>
                  </span>
                </button>
              );
            })}
          </div>
        )}
      </div>
      {drag && <div className="drop-hint">Drop to upload into {folder}</div>}
    </div>
  );
}
