import { useState } from "react";
import { api, type User } from "../api";
import { LiquidGlass } from "../glass/LiquidGlass";
import { HeroMark } from "./HeroMark";

export function Auth({ setup, onDone }: { setup: boolean; onDone: (u: User) => void }) {
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [name, setName] = useState("");
  const [err, setErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    setErr(null);
    setBusy(true);
    try {
      const r = setup ? await api.setup({ username, password, display_name: name }) : await api.login(username, password);
      onDone(r.user);
    } catch (e) {
      setErr((e as Error).message);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="auth">
      <LiquidGlass as="form" className="auth-card" radius={34} bezel={26} refraction={26} blur={14} aberration={0.45} fill="rgba(7,12,32,0.35)" tint="rgba(255,255,255,0.015)" onSubmit={submit}>
        <div className="auth-logo">
          <HeroMark size={92} />
        </div>
        <h1>mními</h1>
        <p className="muted">{setup ? "Set up your home cloud. This first account is the admin." : "Your photos and files, on your own network."}</p>
        {setup && (
          <label>
            <span>Your name</span>
            <input value={name} onChange={(e) => setName(e.target.value)} placeholder="Vansh" autoComplete="name" />
          </label>
        )}
        <label>
          <span>Username</span>
          <input value={username} onChange={(e) => setUsername(e.target.value)} autoComplete="username" autoCapitalize="none" required />
        </label>
        <label>
          <span>Password</span>
          <input
            type="password"
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            autoComplete={setup ? "new-password" : "current-password"}
            minLength={setup ? 6 : undefined}
            required
          />
        </label>
        {err && <div className="auth-err">{err}</div>}
        <button className="btn primary" disabled={busy}>
          {busy ? "…" : setup ? "Create account" : "Sign in"}
        </button>
      </LiquidGlass>
    </div>
  );
}
