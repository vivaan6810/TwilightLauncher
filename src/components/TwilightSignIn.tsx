import { useState } from "react";
import { Channel, invoke } from "@tauri-apps/api/core";
import { isTauriDesktop } from "../lib/bridge";
import type { LauncherStateSnapshot } from "../types/launcher";

// Sizes are whole class strings so a caller never has to fight the base padding
// with Tailwind's generated order.
const sizes = { default: "px-4 py-2", large: "px-6 py-3" } as const;

export function TwilightSignIn({ label = "Sign in with Microsoft", onAccount, size = "default" }: {
  label?: string;
  onAccount: (state: LauncherStateSnapshot) => void;
  size?: keyof typeof sizes;
}) {
  const [busy, setBusy] = useState(false);
  const [prompt, setPrompt] = useState<{ code: string; url: string } | null>(null);
  const [message, setMessage] = useState("");

  async function open(url: string) {
    try { await invoke("open_horizon_sign_in_page", { url }); }
    catch { setMessage("Could not open the browser. Copy the address and open it manually."); }
  }

  async function copy(value: string, name: string) {
    try { await navigator.clipboard.writeText(value); setMessage(`${name} copied.`); }
    catch { setMessage("Select the text and copy it manually."); }
  }

  async function signIn() {
    if (busy) return;
    setBusy(true);
    setMessage("Connecting to Microsoft…");
    const output = new Channel<string>();
    let opened = false;
    output.onmessage = line => {
      const prompt = /^To sign in, open (https:\/\/\S+) in a browser and enter the code ([A-Z0-9-]{4,16})\s*$/i.exec(line);
      if (prompt) {
        const [, url, code] = prompt;
        setPrompt({ url, code });
        setMessage("");
        if (!opened) { opened = true; void open(url); }
      } else if (line.startsWith("Downloading")) {
        setMessage(line);
      }
    };
    try {
      onAccount(await invoke<LauncherStateSnapshot>("sign_in_for_twilight", { output }));
      setMessage("Signed in for Java and Rust Edition.");
    } catch (error) { setMessage(String(error)); }
    finally { setPrompt(null); setBusy(false); }
  }

  return <div className="space-y-2">
    <button type="button" disabled={!isTauriDesktop() || busy} onClick={() => void signIn()}
      className={`rounded-xl bg-accent text-sm font-semibold text-accent-fg disabled:opacity-50 ${sizes[size]}`}>{busy ? "Signing in…" : label}</button>
    {prompt && <div className="space-y-2 rounded-xl bg-elevated p-3">
      <p className="text-xs">Enter this code in your browser.</p>
      <code className="select-all text-lg font-semibold">{prompt.code}</code>
      <p className="select-all break-all text-xs text-muted">{prompt.url}</p>
      <div className="flex flex-wrap gap-2 text-xs">
        <button type="button" onClick={() => void copy(prompt.code, "Code")}>Copy code</button>
        <button type="button" onClick={() => void open(prompt.url)}>Open browser</button>
        <button type="button" onClick={() => void copy(prompt.url, "Address")}>Copy address</button>
      </div>
    </div>}
    {message && <p role="status" className="break-words text-xs text-muted">{message}</p>}
  </div>;
}
