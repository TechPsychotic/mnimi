import { useEffect, useMemo, useRef, useState } from "react";
import { thumbUrl, type Asset } from "../api";
import { Icon } from "../icons";
import { fmtDay, fmtDuration, groupByDay, justify } from "../util";

type Props = {
  items: Asset[];
  onOpen: (index: number) => void;
  selected?: Set<number>;
  onToggleSelect?: (id: number, range: boolean) => void;
  onEndReached?: () => void;
  /** Group under day headers (timeline) or one block (album). */
  grouped?: boolean;
  rowHeight?: number;
  empty?: React.ReactNode;
};

const GAP = 4;

/** Justified, day-grouped photo grid. Selection: hover checkbox (desktop) or
 * long-press (touch); once anything is selected, a tap toggles. */
export function PhotoGrid({ items, onOpen, selected, onToggleSelect, onEndReached, grouped = true, rowHeight, empty }: Props) {
  const ref = useRef<HTMLDivElement>(null);
  const sentinel = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(0);

  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    // Content width (excludes padding), floored so rounding never overflows.
    const measure = () => {
      const cs = getComputedStyle(el);
      setWidth(Math.floor(el.clientWidth - parseFloat(cs.paddingLeft) - parseFloat(cs.paddingRight)) - 1);
    };
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    measure();
    return () => ro.disconnect();
  }, []);

  useEffect(() => {
    const el = sentinel.current;
    if (!el || !onEndReached) return;
    const io = new IntersectionObserver((e) => e[0].isIntersecting && onEndReached(), { rootMargin: "800px" });
    io.observe(el);
    return () => io.disconnect();
  }, [onEndReached, items.length]);

  const target = rowHeight ?? (width < 520 ? 118 : width < 900 ? 170 : 210);
  const index = useMemo(() => new Map(items.map((a, i) => [a.id, i])), [items]);
  const groups = useMemo(() => (grouped ? groupByDay(items) : [{ day: 0, ts: 0, items }]), [items, grouped]);
  const selecting = !!selected && selected.size > 0;

  const press = useRef<{ id: number; t: ReturnType<typeof setTimeout>; fired: boolean } | null>(null);

  if (!items.length) return <div className="grid-empty">{empty ?? "Nothing here yet."}</div>;

  return (
    <div className="pgrid" ref={ref}>
      {width > 0 &&
        groups.map((g) => (
          <section key={g.day} className="pgrid-day">
            {grouped && <h3 className="pgrid-h">{fmtDay(g.ts)}</h3>}
            {justify(g.items, width, target, GAP).map((row, ri) => (
              <div key={ri} className="pgrid-row" style={{ height: row.height, gap: GAP }}>
                {row.items.map((a) => {
                  const sel = selected?.has(a.id);
                  const r = Math.min(3, Math.max(0.4, a.width && a.height ? a.width / a.height : 1));
                  return (
                    <div
                      key={a.id}
                      className={`tile ${sel ? "sel" : ""} ${selecting ? "selecting" : ""}`}
                      style={{ width: row.height * r }}
                      onClick={(e) => {
                        if (press.current?.fired) return;
                        if (selecting || e.shiftKey || e.metaKey || e.ctrlKey) onToggleSelect?.(a.id, e.shiftKey);
                        else onOpen(index.get(a.id)!);
                      }}
                      onTouchStart={() => {
                        if (!onToggleSelect) return;
                        const t = setTimeout(() => {
                          press.current = { id: a.id, t, fired: true };
                          onToggleSelect(a.id, false);
                          navigator.vibrate?.(10);
                        }, 450);
                        press.current = { id: a.id, t, fired: false };
                      }}
                      onTouchEnd={() => {
                        if (press.current) clearTimeout(press.current.t);
                        setTimeout(() => (press.current = null), 50);
                      }}
                      onTouchMove={() => press.current && clearTimeout(press.current.t)}
                      onContextMenu={(e) => onToggleSelect && "ontouchstart" in window && e.preventDefault()}
                    >
                      <img src={thumbUrl(a.id)} loading="lazy" decoding="async" alt={a.filename} draggable={false} />
                      {a.media === "video" && (
                        <span className="tile-badge">
                          <Icon name="play" size={11} fill /> {fmtDuration(a.duration)}
                        </span>
                      )}
                      {a.favorite && (
                        <span className="tile-fav">
                          <Icon name="heart" size={13} fill />
                        </span>
                      )}
                      {onToggleSelect && (
                        <button
                          className="tile-check"
                          aria-label="Select"
                          onClick={(e) => {
                            e.stopPropagation();
                            onToggleSelect(a.id, e.shiftKey);
                          }}
                        >
                          <Icon name="check" size={13} />
                        </button>
                      )}
                    </div>
                  );
                })}
              </div>
            ))}
          </section>
        ))}
      <div ref={sentinel} style={{ height: 1 }} />
    </div>
  );
}

/** Selection state with shift-range support over an ordered list. */
export function useSelection(items: Asset[]) {
  const [selected, setSelected] = useState<Set<number>>(new Set());
  const last = useRef<number | null>(null);
  const toggle = (id: number, range: boolean) => {
    setSelected((prev) => {
      const next = new Set(prev);
      if (range && last.current !== null) {
        const ids = items.map((a) => a.id);
        const [a, b] = [ids.indexOf(last.current), ids.indexOf(id)].sort((x, y) => x - y);
        if (a >= 0 && b >= 0) ids.slice(a, b + 1).forEach((i) => next.add(i));
      } else if (next.has(id)) next.delete(id);
      else next.add(id);
      last.current = id;
      return next;
    });
  };
  const clear = () => setSelected(new Set());
  return { selected, toggle, clear };
}
