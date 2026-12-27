import { MinecraftNotice } from "./MinecraftNotice";
import { TwilightSignIn } from "./TwilightSignIn";
import { Weather } from "./Weather";
import { useState } from "react";
import { LauncherBridge, offlineNameError } from "../lib/bridge";
import type { LauncherStateSnapshot } from "../types/launcher";
import { TitleBar } from "./TitleBar";

export function AccountWelcome({ settings, onAccount, onSkip }: {
  settings: LauncherStateSnapshot["settings"];
  onAccount: (state: LauncherStateSnapshot) => void;
  onSkip: () => void;
}) {
  const [method, setMethod] = useState<"offline" | null>(null);
  const [input, setInput] = useState("");
  const invalid = offlineNameError(input);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  return (
    <div className="launcher-shell relative isolate flex h-screen w-screen flex-col overflow-hidden text-fg">
      <Weather settings={settings} />
      <TitleBar />
      <div className="grid flex-1 min-h-0 place-items-center overflow-auto px-5">
        <section className="flex w-full max-w-lg flex-col items-center gap-7 text-center">
        <h1 className="launcher-heading text-3xl sm:text-4xl">Welcome to <span className="boot-word">Twilight</span> <span className="boot-word">Launcher</span></h1>
        {method === null ? (
          <div className="flex flex-wrap justify-center gap-3">
            <TwilightSignIn size="large" onAccount={onAccount} />
            <button type="button" className="rounded-xl bg-elevated px-6 py-3 text-sm font-semibold" onClick={() => setMethod("offline")}>Offline</button>
          </div>
        ) : (
          <form className="flex w-full max-w-sm flex-col items-center gap-3" onSubmit={async event => {
            event.preventDefault();
            const value = input.trim();
            if (busy || invalid) return;
            setBusy(true);
            setError("");
            try {
              const state = await LauncherBridge.createOfflineAccount(value, null);
              onAccount(state);
            } catch (err) {
              setError(String(err));
            } finally {
              setBusy(false);
            }
          }}>
            <input autoFocus required disabled={busy} type="text" aria-label="Username" placeholder="Username"
              className="w-full rounded-xl bg-elevated px-4 py-3 text-sm"
              aria-invalid={!!input && !!invalid} aria-describedby="name-hint"
              value={input} onChange={event => { setInput(event.currentTarget.value); setError(""); }} />
            <span id="name-hint" aria-live="polite" className="text-xs text-muted">{input && invalid}</span>
            <div className="flex gap-3">
              <button type="button" disabled={busy} className="rounded-xl px-4 py-2 text-xs text-muted" onClick={() => {
                setMethod(null);
                setInput("");
                setError("");
              }}>Back</button>
              <button disabled={busy || !!invalid} className="rounded-xl bg-accent px-4 py-2 text-xs font-semibold text-accent-fg disabled:opacity-50">
                {busy ? "Saving…" : "Continue"}
              </button>
            </div>
            {error && <p role="alert" className="break-all text-xs text-muted">{error}</p>}
          </form>
        )}
        <button type="button" disabled={busy} className="text-[11px] text-muted hover:text-fg" onClick={onSkip}>Skip for now</button>
        </section>
    <MinecraftNotice />
      </div>
    </div>
  );
}
