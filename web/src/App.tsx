import { useEffect, useState } from "react";
import { api, setUnauthorizedHandler, type Status } from "./api";
import { Auth } from "./components/Auth";
import { Background } from "./components/Background";
import { Desktop } from "./components/Desktop";
import { Logo } from "./components/Logo";
import { Mobile } from "./components/Mobile";
import { Viewer } from "./components/Viewer";
import { LiquidGlass } from "./glass/LiquidGlass";
import { useApp } from "./store";

const PHONE_Q = "(max-width: 760px), (pointer: coarse) and (max-width: 1024px)";

function usePhone() {
  const [phone, setPhone] = useState(() => matchMedia(PHONE_Q).matches);
  useEffect(() => {
    const m = matchMedia(PHONE_Q);
    const on = () => setPhone(m.matches);
    m.addEventListener("change", on);
    return () => m.removeEventListener("change", on);
  }, []);
  return phone;
}

export default function App() {
  const [status, setStatus] = useState<Status | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const user = useApp((s) => s.user);
  const setUser = useApp((s) => s.setUser);
  const toast = useApp((s) => s.toast);
  const phone = usePhone();

  useEffect(() => {
    setUnauthorizedHandler(() => setUser(null));
    api
      .status()
      .then((s) => {
        setStatus(s);
        setUser(s.user);
      })
      .catch((e) => setErr(e.message));
  }, [setUser]);

  let body: React.ReactNode;
  if (err) body = <div className="splash">Can’t reach the mními server: {err}</div>;
  else if (!status)
    body = (
      <div className="splash">
        <Logo size={64} />
      </div>
    );
  else if (!user)
    body = (
      <Auth
        setup={status.needs_setup}
        onDone={(u) => {
          setStatus({ ...status, needs_setup: false });
          setUser(u);
        }}
      />
    );
  else body = phone ? <Mobile /> : <Desktop />;

  return (
    <>
      {/* On phones the signed-in gallery is opaque ink: unmount the WebGL
          wallpaper so it doesn't render (and drain battery) behind it. */}
      {!(phone && user) && <Background />}
      {body}
      {user && <Viewer />}
      {toast && (
        <LiquidGlass className="toast" radius={22} bezel={20} refraction={28} magnify={0.04} blur={3} tint="rgba(6,9,22,0.35)">
          {toast}
        </LiquidGlass>
      )}
    </>
  );
}
