import { useRef } from "react";
import { Icon } from "../icons";
import { useUploads } from "../uploads";
import { fmtBytes } from "../util";

export default function Upload() {
  const items = useUploads((s) => s.items);
  const add = useUploads((s) => s.add);
  const clearDone = useUploads((s) => s.clearDone);
  const files = useRef<HTMLInputElement>(null);
  const dir = useRef<HTMLInputElement>(null);

  const done = items.filter((i) => i.state === "done").length;
  const dup = items.filter((i) => i.state === "duplicate").length;
  const err = items.filter((i) => i.state === "error").length;
  const active = items.filter((i) => i.state === "queued" || i.state === "uploading");

  return (
    <div className="app upload">
      <div className="app-head">
      <div
        className="dropzone"
        onDragOver={(e) => e.preventDefault()}
        onDrop={(e) => {
          e.preventDefault();
          add([...e.dataTransfer.files]);
        }}
      >
        <Icon name="upload" size={34} />
        <b>Drop photos & videos to back them up</b>
        <span className="muted small">Already-stored files are detected and skipped automatically.</span>
        <div className="row">
          <button className="btn primary" onClick={() => files.current?.click()}>
            Choose files
          </button>
          <button className="btn" onClick={() => dir.current?.click()}>
            Choose folder
          </button>
        </div>
        <input ref={files} type="file" multiple accept="image/*,video/*" hidden onChange={(e) => (add([...(e.target.files ?? [])]), (e.target.value = ""))} />
        <input
          ref={dir}
          type="file"
          hidden
          webkitdirectory=""
          onChange={(e) => (add([...(e.target.files ?? [])]), (e.target.value = ""))}
        />
      </div>
      {items.length > 0 && (
        <div className="up-summary">
          <span>
            {active.length > 0 ? `${active.length} remaining · ` : ""}
            {done} uploaded{dup ? ` · ${dup} already stored` : ""}
            {err ? ` · ${err} failed` : ""}
          </span>
          <span className="spacer" />
          <button className="btn sm" onClick={clearDone}>
            Clear finished
          </button>
        </div>
      )}
      </div>
      <div className="app-scroll up-list">
        {[...items].reverse().map((i) => (
          <div key={i.id} className={`up-item ${i.state}`}>
            <span className="up-name" title={i.name}>
              {i.name}
            </span>
            <span className="dim small">
              {i.state === "error" ? i.error : i.state === "duplicate" ? "already stored" : fmtBytes(i.size)}
              {i.folder ? ` → ${i.folder}` : ""}
            </span>
            <span className="up-bar">
              <span style={{ width: `${Math.round(i.progress * 100)}%` }} />
            </span>
          </div>
        ))}
      </div>
    </div>
  );
}
