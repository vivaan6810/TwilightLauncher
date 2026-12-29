import { useCallback, useEffect, useRef, useState } from "react";
import { invokeCommand } from "../lib/bridge";
import type { CloudServer, LauncherStateSnapshot, Profile } from "../types/launcher";

type Props = {
  state: LauncherStateSnapshot;
  selectedProfile: Profile | null;
  playing: boolean;
  onJoin: (server: CloudServer, address?: string) => void | Promise<void>;
};

/** The backend may give the join address as a string or a {host, port} object. */
export function cloudServerAddress(server: CloudServer): string | undefined {
  const fallbackPort = typeof server.port === "number" && server.port > 0 ? server.port : undefined;
  const withPort = (host: string, port?: number) => {
    const clean = host.trim();
    if (!clean) return undefined;
    const resolved = port ?? fallbackPort;
    // "[2001:db8::1]" or "[2001:db8::1]:25566" already carries its brackets.
    if (clean.startsWith("[")) {
      return resolved && !/\]:\d+$/.test(clean) ? `${clean}:${resolved}` : clean;
    }
    const colons = clean.split(":").length - 1;
    // A bare IPv6 host needs brackets before a port can follow it.
    if (colons >= 2) return `[${clean}]${resolved ? `:${resolved}` : ""}`;
    if (colons === 1) {
      const portPart = clean.slice(clean.indexOf(":") + 1);
      if (/^\d+$/.test(portPart)) return clean;
      return resolved ? `${clean.slice(0, clean.indexOf(":"))}:${resolved}` : clean;
    }
    return resolved ? `${clean}:${resolved}` : clean;
  };
  const raw = server.address as { host?: unknown; address?: unknown; port?: unknown } | string | undefined;
  if (typeof raw === "string") return withPort(raw, undefined);
  if (raw && typeof raw === "object") {
    const host = typeof raw.host === "string" ? raw.host : typeof raw.address === "string" ? raw.address : "";
    return withPort(host, typeof raw.port === "number" && raw.port > 0 ? raw.port : undefined);
  }
  return undefined;
}

/** Maintenance may arrive as a boolean or as a status string. */
export function cloudServerMaintenance(server: CloudServer): boolean {
  if (server.maintenance === true) return true;
  const status = typeof server.status === "string" ? server.status.toLowerCase() : "";
  return status === "maintenance" || status === "down" || status === "unavailable";
}

export function ServersView({ state, selectedProfile, playing, onJoin }: Props) {
  const account = state.accounts.find(a => a.active && a.account_type === "offline" && !a.external_yggdrasil_url);
  const accountId = account?.id;
  // Tagged with the account it was loaded for: switching accounts must
  // never show (or join through) another account's stale list.
  const [servers, setServers] = useState<{ accountId: string; list: CloudServer[] } | null>(null);
  const loadSeq = useRef(0);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState("");
  // Join state is keyed by profile (profileId + server id): another
  // profile has its own ticket file and stays joinable meanwhile.
  const [joining, setJoining] = useState("");

  const load = useCallback(async () => {
    const seq = ++loadSeq.current;
    if (!accountId) {
      setServers(null);
      setLoading(false);
      return;
    }
    setLoading(true);
    setError("");
    try {
      const next = await invokeCommand<CloudServer[]>("list_cloud_servers", { accountId });
      if (loadSeq.current !== seq) return; // account moved on; drop the stale reply
      setServers({ accountId, list: Array.isArray(next) ? next : [] });
    } catch (err) {
      if (loadSeq.current !== seq) return;
      setError(String(err));
      setServers(null);
    } finally {
      if (loadSeq.current === seq) setLoading(false);
    }
  }, [accountId]);

  const visibleServers = servers && servers.accountId === accountId ? servers.list : null;

  useEffect(() => { void load(); }, [load]);

  return <div className="grid gap-4">
    <div className="flex items-start justify-between gap-3">
      <div>
        <h2 className="launcher-heading text-2xl">Servers</h2>
        <p className="text-sm text-muted">
          Join launches {selectedProfile
            ? <span className="text-fg">{selectedProfile.name}</span>
            : "your selected profile"} with a fresh verified ticket.
        </p>
      </div>
      <button type="button" disabled={loading || !accountId}
        className="rounded-lg border border-border px-3 py-2 text-xs hover:bg-elevated disabled:opacity-50"
        onClick={() => void load()}>Refresh</button>
    </div>
    {!state.settings.cloud_api_base_url && <p className="text-sm text-muted">Cloud accounts are not configured on this device.</p>}
    {state.settings.cloud_api_base_url && !account && (
      <p className="text-sm text-muted">Select an offline account in the title bar to see servers.</p>
    )}
    {error && <p role="alert" className="text-sm text-red-400">{error}</p>}
    {loading && <p role="status" className="text-sm text-muted">Loading servers…</p>}
    {!loading && visibleServers && visibleServers.length === 0 && !error && (
      <p className="text-sm text-muted">No servers available right now.</p>
    )}
    <div className="grid gap-3 sm:grid-cols-2">
      {visibleServers?.map(server => {
        const maintenance = cloudServerMaintenance(server);
        const address = cloudServerAddress(server);
        const platform = typeof server.platform === "string" ? server.platform : "";
        const mode = typeof server.online_mode === "boolean" ? (server.online_mode ? "Premium" : "Cracked/offline") : "";
        const joinKey = selectedProfile ? `${selectedProfile.id}\u0000${server.id}` : "";
        const joiningThisProfile = !!selectedProfile && joining.startsWith(`${selectedProfile.id}\u0000`);
        return <div key={server.id} className="grid gap-3 rounded-xl border border-border bg-surface p-4">
          <div className="flex items-center justify-between gap-2">
            <h3 className="font-semibold">{server.name || server.id}</h3>
            {maintenance && <span className="rounded-full bg-amber-500/15 px-2 py-0.5 text-[11px] font-medium text-amber-400">Maintenance</span>}
          </div>
          <p className="text-xs text-muted">{[platform, mode, address ?? ""].filter(Boolean).join(" · ") || "Community server"}</p>
          <button type="button" disabled={!accountId || maintenance || playing || !selectedProfile || joiningThisProfile}
            className="rounded-lg bg-accent px-3 py-2 text-xs font-semibold text-accent-fg disabled:opacity-50"
            onClick={async () => {
              setJoining(joinKey);
              try { await onJoin(server, address); } finally { setJoining(""); }
            }}>
            {maintenance ? "Under maintenance" : playing ? "Profile running" : joining === joinKey ? "Joining…" : "Join server"}
          </button>
        </div>;
      })}
    </div>
  </div>;
}
