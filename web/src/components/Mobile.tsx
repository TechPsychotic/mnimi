import { useRef, useState } from "react";
import { Lens } from "../glass/Lens";
import Albums from "../apps/Albums";
import Files from "../apps/Files";
import Photos from "../apps/Photos";
import Settings from "../apps/Settings";
import { LiquidGlass } from "../glass/LiquidGlass";
import { Icon } from "../icons";
import { useApp } from "../store";
import { useUploads } from "../uploads";
import { Wordmark } from "./Logo";

type Tab = "photos" | "albums" | "files" | "settings";
const TABS: { id: Tab; label: string; icon: string }[] = [
  { id: "photos", label: "Photos", icon: "photos" },
  { id: "albums", label: "Albums", icon: "albums" },
  { id: "files", label: "Files", icon: "folder" },
  { id: "settings", label: "You", icon: "users" },
];

/** Phone layout (mními-photos): full-bleed gallery, floating glass tab bar. */
export function Mobile() {
  const [tab, setTab] = useState<Tab>(() => (sessionStorage.getItem("mnimi.tab") as Tab) ?? "photos");
  const [searching, setSearching] = useState(false);
  const [q, setQ] = useState("");
  const user = useApp((s) => s.user);
  const add = useUploads((s) => s.add);
  const items = useUploads((s) => s.items);
  const active = items.filter((i) => i.state === "queued" || i.state === "uploading").length;
  const input = useRef<HTMLInputElement>(null);
  const tabbar = useRef<HTMLElement>(null);

  const go = (t: Tab) => {
    setTab(t);
    sessionStorage.setItem("mnimi.tab", t);
  };

  return (
    <div className="mobile">
      <LiquidGlass as="header" className={`m-head ${searching && tab === "photos" ? "wide" : ""}`} radius={24} bezel={22} refraction={32} magnify={0.03} blur={2} tint="rgba(6,9,22,0.3)">
        {searching && tab === "photos" ? (
          <div className="search grow">
            <Icon name="search" size={16} />
            <input autoFocus placeholder="Search your photos" value={q} onChange={(e) => setQ(e.target.value)} />
            <button
              className="icon-btn xs"
              onClick={() => {
                setSearching(false);
                setQ("");
              }}
              aria-label="Close search"
            >
              <Icon name="close" size={14} />
            </button>
          </div>
        ) : (
          <>
            <Wordmark size={22} />
            {tab === "photos" && (
              <button className="icon-btn sm" onClick={() => setSearching(true)} aria-label="Search">
                <Icon name="search" size={18} />
              </button>
            )}
            <button className="avatar sm" onClick={() => go("settings")}>
              {user?.display_name[0]?.toUpperCase()}
            </button>
          </>
        )}
      </LiquidGlass>
      {active > 0 && (
        <LiquidGlass className="m-progress" radius={18} bezel={18} refraction={24} blur={3}>
          <span className="spinner" /> Backing up {active} item{active > 1 ? "s" : ""}…
        </LiquidGlass>
      )}
      <main className="m-main">
        {tab === "photos" && <Photos search={q} />}
        {tab === "albums" && <Albums />}
        {tab === "files" && <Files />}
        {tab === "settings" && <Settings />}
      </main>
      {tab === "photos" && (
        <>
          <LiquidGlass as="button" className="fab" radius={30} bezel={30} refraction={40} magnify={0.12} blur={0.5} aberration={0.4} onClick={() => input.current?.click()} aria-label="Back up photos">
            <Icon name="upload" size={22} />
          </LiquidGlass>
          <input ref={input} type="file" multiple accept="image/*,video/*" hidden onChange={(e) => (add([...(e.target.files ?? [])]), (e.target.value = ""))} />
        </>
      )}
      <div className="tabbar-wrap">
      <LiquidGlass ref={tabbar} as="nav" className="tabbar" radius={30} bezel={30} refraction={42} magnify={0.04} blur={3} aberration={0.4} tint="rgba(6,9,22,0.32)">
        {TABS.map((t) => (
          <button key={t.id} data-lens-on={tab === t.id} className={`tab ${tab === t.id ? "on" : ""}`} onClick={() => go(t.id)}>
            <Icon name={t.icon} size={22} />
            <span>{t.label}</span>
          </button>
        ))}
        <Lens host={tabbar} dep={tab} />
      </LiquidGlass>
      </div>
    </div>
  );
}
