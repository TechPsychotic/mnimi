import { useCallback, useEffect, useRef, useState } from "react";
import { api, type Asset, type Facets, type SourceKind, type TimelineQuery } from "../api";
import { AlbumPicker } from "../components/AlbumPicker";
import { PhotoGrid, useSelection } from "../components/PhotoGrid";
import { LiquidGlass } from "../glass/LiquidGlass";
import { Lens } from "../glass/Lens";
import { Toolbar } from "../glass/Toolbar";
import { Icon } from "../icons";
import { useApp } from "../store";
import { SOURCE_LABEL } from "../util";

type Filter = { key: string; label: string; q: TimelineQuery };

const BASE: Filter[] = [
  { key: "all", label: "All", q: {} },
  { key: "fav", label: "Favourites", q: { favorite: true } },
  { key: "video", label: "Videos", q: { media: "video" } },
  { key: "largest", label: "Largest", q: { sort: "size" } },
  { key: "viewed", label: "Most viewed", q: { sort: "views" } },
];

export default function Photos({ search: externalSearch }: { search?: string }) {
  const rev = useApp((s) => s.rev);
  const openViewer = useApp((s) => s.openViewer);
  const bump = useApp((s) => s.bump);
  const toast = useApp((s) => s.showToast);
  const [items, setItems] = useState<Asset[]>([]);
  const [next, setNext] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [facets, setFacets] = useState<Facets | null>(null);
  const [filter, setFilter] = useState("all");
  const [year, setYear] = useState<number | undefined>();
  const [device, setDevice] = useState<string | undefined>();
  const [q, setQ] = useState("");
  const [picker, setPicker] = useState(false);
  const { selected, toggle, clear } = useSelection(items);
  const search = externalSearch ?? q;

  const filters: Filter[] = [
    ...BASE,
    ...(facets?.sources ?? [])
      .filter((s) => s.key && s.key !== "other")
      .map((s) => ({ key: s.key!, label: SOURCE_LABEL[s.key as SourceKind] ?? s.key!, q: { source: s.key as SourceKind } })),
  ];
  const active = filters.find((f) => f.key === filter) ?? BASE[0];
  const query: TimelineQuery = { ...active.q, year, device, q: search || undefined };
  const qkey = JSON.stringify(query);
  const loadingMore = useRef(false);
  const chipsRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    let dead = false;
    setLoading(true);
    api
      .timeline({ ...query, limit: 300 })
      .then((p) => {
        if (dead) return;
        setItems(p.items);
        setNext(p.next);
      })
      .finally(() => !dead && setLoading(false));
    return () => {
      dead = true;
    };
  }, [qkey, rev]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    api.facets().then(setFacets).catch(() => {});
  }, [rev]);

  const more = useCallback(() => {
    if (!next || loadingMore.current) return;
    loadingMore.current = true;
    api
      .timeline({ ...query, before: next, limit: 300 })
      .then((p) => {
        setItems((prev) => [...prev, ...p.items]);
        setNext(p.next);
      })
      .finally(() => (loadingMore.current = false));
  }, [next, qkey]); // eslint-disable-line react-hooks/exhaustive-deps

  const bulk = async (fn: (id: number) => Promise<unknown>, msg: string) => {
    await Promise.all([...selected].map(fn));
    toast(msg);
    clear();
    bump();
  };

  return (
    <div className="app photos">
      <Toolbar>
        {externalSearch === undefined && (
          <div className="search">
            <Icon name="search" size={15} />
            <input placeholder="Search filenames, cameras, folders…" value={q} onChange={(e) => setQ(e.target.value)} />
          </div>
        )}
        <div className="chips" ref={chipsRef}>
          <Lens host={chipsRef} dep={`${filter}:${filters.length}`} />
          {filters.map((f) => (
            <button key={f.key} data-lens-on={filter === f.key} className={`chip ${filter === f.key ? "on" : ""}`} onClick={() => setFilter(f.key)}>
              {f.label}
            </button>
          ))}
          {facets && facets.years.length > 1 && (
            <select className="chip" value={year ?? ""} onChange={(e) => setYear(e.target.value ? Number(e.target.value) : undefined)}>
              <option value="">Any year</option>
              {facets.years
                .filter((y) => y.key)
                .sort((a, b) => Number(b.key) - Number(a.key))
                .map((y) => (
                  <option key={y.key} value={y.key!}>
                    {y.key} ({y.count})
                  </option>
                ))}
            </select>
          )}
          {facets && facets.devices.length > 1 && (
            <select className="chip" value={device ?? ""} onChange={(e) => setDevice(e.target.value || undefined)}>
              <option value="">All devices</option>
              {facets.devices.map((d) => (
                <option key={d.key} value={d.key!}>
                  {d.label} ({d.count})
                </option>
              ))}
            </select>
          )}
        </div>
      </Toolbar>

      {selected.size > 0 && (
        <LiquidGlass className="selbar" radius={26} bezel={24} refraction={34} magnify={0.03} blur={4} tint="rgba(6,9,22,0.4)">
          <button className="icon-btn sm" onClick={clear} aria-label="Clear selection">
            <Icon name="close" size={16} />
          </button>
          <b>{selected.size} selected</b>
          <span className="spacer" />
          <button className="btn" onClick={() => setPicker(true)}>
            <Icon name="albums" size={15} /> Add to album
          </button>
          <button className="btn" onClick={() => bulk((id) => api.patchAsset(id, { favorite: true }), "Added to favourites")}>
            <Icon name="heart" size={15} /> Favourite
          </button>
          <button className="btn danger" onClick={() => bulk((id) => api.trash(id), `Moved ${selected.size} to trash`)}>
            <Icon name="trash" size={15} />
          </button>
        </LiquidGlass>
      )}

      <div className="app-scroll">
        {loading && !items.length ? (
          <div className="grid-empty">Loading…</div>
        ) : (
          <PhotoGrid
            items={items}
            onOpen={(i) => openViewer(items, i)}
            selected={selected}
            onToggleSelect={toggle}
            onEndReached={more}
            grouped={!active.q.sort}
            empty={
              search || filter !== "all" || year || device ? (
                "No matches."
              ) : (
                <div className="welcome">
                  <Icon name="photos" size={40} />
                  <h3>No photos yet</h3>
                  <p className="muted">Drop photos anywhere, use Upload, or import a folder on the server with <code>mnimi import</code>.</p>
                </div>
              )
            }
          />
        )}
      </div>
      {picker && <AlbumPicker ids={[...selected]} onClose={() => setPicker(false)} onDone={clear} />}
    </div>
  );
}
