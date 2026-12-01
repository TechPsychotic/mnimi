import { useEffect, useRef, useState } from "react";
import { Rnd } from "react-rnd";
import Albums from "../apps/Albums";
import Files from "../apps/Files";
import Photos from "../apps/Photos";
import Settings from "../apps/Settings";
import Upload from "../apps/Upload";
import { LiquidGlass } from "../glass/LiquidGlass";
import { Icon } from "../icons";
import { useApp } from "../store";
import { useUploads } from "../uploads";
import { APPS, MIN_H, MIN_W, useWindows, type AppId } from "../windows";
import { Logo, Wordmark } from "./Logo";

const COMPONENTS: Record<AppId, React.ComponentType> = { photos: Photos, files: Files, albums: Albums, upload: Upload, settings: Settings };

export function Desktop() {
  const wins = useWindows((s) => s.wins);
  const focus = useWindows((s) => s.focus);
  const setRect = useWindows((s) => s.setRect);
  const close = useWindows((s) => s.close);
  const toggleMin = useWindows((s) => s.toggleMin);
  const toggleMax = useWindows((s) => s.toggleMax);
  const openWin = useWindows((s) => s.open);
  const addUploads = useUploads((s) => s.add);
  const toast = useApp((s) => s.showToast);
  const area = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ w: window.innerWidth - 24, h: window.innerHeight - 64 });
  const [moving, setMoving] = useState<AppId | null>(null);
  const [drag, setDrag] = useState(false);

  useEffect(() => {
    const el = area.current!;
    const ro = new ResizeObserver(() => setSize({ w: el.clientWidth, h: el.clientHeight }));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const top = Math.max(...APPS.map((a) => (wins[a.id].open && !wins[a.id].min ? wins[a.id].z : 0)));

  return (
    <div
      className="desktop"
      onDragOver={(e) => {
        if (e.dataTransfer.types.includes("Files")) {
          e.preventDefault();
          setDrag(true);
        }
      }}
      onDragLeave={(e) => e.currentTarget === e.target && setDrag(false)}
      onDrop={(e) => {
        e.preventDefault();
        setDrag(false);
        const files = [...e.dataTransfer.files];
        if (!files.length) return;
        addUploads(files);
        openWin("upload");
        toast(`Backing up ${files.length} item${files.length > 1 ? "s" : ""}`);
      }}
    >
      <TopBar />
      <div className="wm" ref={area}>
        {APPS.map((app) => {
          const w = wins[app.id];
          if (!w.open || w.min) return null;
          const C = COMPONENTS[app.id];
          const max = w.max;
          // Keep windows reachable after the browser shrinks.
          const x = Math.min(w.x, Math.max(0, size.w - 120));
          const y = Math.min(w.y, Math.max(0, size.h - 60));
          return (
            <Rnd
              key={app.id}
              size={max ? { width: size.w, height: size.h } : { width: Math.min(w.w, size.w), height: Math.min(w.h, size.h) }}
              position={max ? { x: 0, y: 0 } : { x, y }}
              minWidth={MIN_W}
              minHeight={MIN_H}
              bounds="parent"
              dragHandleClassName="win-drag"
              cancel=".win-ctrls"
              disableDragging={max}
              enableResizing={!max}
              style={{ zIndex: w.z }}
              onMouseDown={() => focus(app.id)}
              onResizeStart={() => setMoving(app.id)}
              onDragStop={(_e, d) => setRect(app.id, { x: Math.max(0, d.x), y: Math.max(0, d.y) })}
              onResizeStop={(_e, _d, ref, _delta, pos) => {
                setMoving(null);
                setRect(app.id, { x: pos.x, y: pos.y, w: ref.offsetWidth, h: ref.offsetHeight });
              }}
            >
              <LiquidGlass
                as="section"
                className={`win ${w.z === top ? "active" : "inactive"}`}
                aria-label={app.title}
                radius={max ? 22 : 28}
                // Ring mode (auto for big surfaces): refraction runs only in thin
                // edge strips, so the frame bends what's behind it at ~60 fps.
                bezel={18}
                refraction={18}
                blur={10}
                saturate={180}
                aberration={0.4}
                fill="rgba(7,10,24,0.62)"
                tint="rgba(255,255,255,0.015)"
                frozen={moving === app.id}
                style={{ height: "100%" }}
              >
                <header className="win-drag" onDoubleClick={() => toggleMax(app.id)}>
                  <span className="win-ctrls">
                    <button className="tl close" onClick={() => close(app.id)} aria-label="Close" />
                    <button className="tl min" onClick={() => toggleMin(app.id)} aria-label="Minimise" />
                    <button className="tl max" onClick={() => toggleMax(app.id)} aria-label="Maximise" />
                  </span>
                  <span className="win-title">{app.title}</span>
                </header>
                <div className="sheet">
                  <C />
                </div>
              </LiquidGlass>
            </Rnd>
          );
        })}
        {APPS.every((a) => !wins[a.id].open || wins[a.id].min) && (
          <div className="desk-empty">
            <Logo size={110} />
            <p>Open an app from the dock, or drop photos anywhere to back them up.</p>
          </div>
        )}
      </div>
      <Dock />
      {drag && (
        <div className="drop-overlay">
          <LiquidGlass className="drop-card" radius={30} bezel={30} refraction={40} magnify={0.06} blur={2}>
            <Icon name="upload" size={34} />
            <span>Drop to back up</span>
          </LiquidGlass>
        </div>
      )}
    </div>
  );
}

function TopBar() {
  const user = useApp((s) => s.user);
  const openWin = useWindows((s) => s.open);
  const [now, setNow] = useState(new Date());
  useEffect(() => {
    const t = setInterval(() => setNow(new Date()), 15_000);
    return () => clearInterval(t);
  }, []);
  return (
    <header className="menubar">
      <LiquidGlass className="menubar-pill" radius={21} bezel={20} refraction={26} magnify={0.03} blur={1.5} tint="rgba(6,10,26,0.18)">
        <Wordmark size={22} />
        <span className="menubar-sep" />
        <span className="menubar-clock">
          {now.toLocaleDateString(undefined, { weekday: "short", day: "numeric", month: "short" })}
          {"  "}
          {now.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" })}
        </span>
        <button className="avatar sm" title={user?.display_name} onClick={() => openWin("settings")}>
          {user?.display_name[0]?.toUpperCase()}
        </button>
      </LiquidGlass>
    </header>
  );
}

function Dock() {
  const wins = useWindows((s) => s.wins);
  const open = useWindows((s) => s.open);
  const toggleMin = useWindows((s) => s.toggleMin);
  const topZ = useWindows((s) => s.topZ);
  const pending = useUploads((s) => s.items.filter((i) => i.state === "queued" || i.state === "uploading").length);
  return (
    <div className="dock-wrap">
      <LiquidGlass as="nav" className="dock" aria-label="Apps" radius={32} bezel={32} refraction={44} magnify={0.05} blur={0.5} saturate={210} aberration={0.3} tint="rgba(255,255,255,0.02)">
        {APPS.map((a) => {
          const w = wins[a.id];
          return (
            <button
              key={a.id}
              className={`dock-item ${w.open ? "open" : ""}`}
              title={a.title}
              onClick={() => {
                // Click: open / raise; click again when frontmost: minimise.
                if (w.open && !w.min && w.z === topZ) toggleMin(a.id);
                else open(a.id);
              }}
            >
              <span className="dock-icon">
                <Icon name={a.icon} size={24} />
              </span>
              <span className="dot" />
              {a.id === "upload" && pending > 0 && <span className="dock-badge">{pending}</span>}
              <span className="dock-label">{a.title}</span>
            </button>
          );
        })}
      </LiquidGlass>
    </div>
  );
}
