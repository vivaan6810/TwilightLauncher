import { MinecraftNotice } from "./MinecraftNotice";
import { profileBanner } from "../lib/profileBanner";
import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Globe, Play, Server } from "lucide-react";
import { isTauriDesktop } from "../lib/bridge";
import type { Profile } from "../types/launcher";
import { ProfileIcon } from "./ProfileIcon";
import { loadShelves } from "./InstanceLibrary";
import { isRestoredWorld } from "../lib/worlds";

type Destination = { profile: string; kind: "world" | "server"; name: string; target: string; icon?: string | null };

export function HomeScreen({ profiles, playing, play, openProfiles, openProfile }: {
  profiles: Profile[];
  playing: boolean;
  play: (profile: Profile, world?: string, server?: string) => void;
  openProfiles: () => void;
  openProfile: (profile: Profile) => void;
}) {
  const [pending, setPending] = useState(isTauriDesktop);
  const [destinations, setDestinations] = useState<Destination[]>([]);
  const [error, setError] = useState("");
  const shelves = loadShelves();
  const visible = profiles.filter(profile => !shelves[profile.id]?.hidden);
  const byId = new Map(visible.map(profile => [profile.id, profile]));
  const recent = visible.filter(profile => profile.last_played)
    .sort((a, b) => Date.parse(b.last_played!) - Date.parse(a.last_played!)).slice(0, 6);
  useEffect(() => {
    if (!isTauriDesktop()) return;
    let active = true;
    let timer: ReturnType<typeof setTimeout>;
    let busy = false;
    async function refresh() {
      clearTimeout(timer);
      if (document.hidden || busy) return;
      busy = true;
      try {
        const items = await invoke<Destination[]>("recent_destinations", { visibleProfileIds: visible.map(profile => profile.id) });
        if (active) { setDestinations(items); setError(""); }
      } catch (cause) { if (active) setError(String(cause)); }
      if (active) setPending(false);
      busy = false;
      if (active && playing && !document.hidden) timer = setTimeout(refresh, 15000);
    }
    void refresh();
    document.addEventListener("visibilitychange", refresh);
    return () => {
      active = false;
      clearTimeout(timer);
      document.removeEventListener("visibilitychange", refresh);
    };
  }, [profiles, playing, visible.map(profile => profile.id).join("\0")]);
  // Restored snapshots are library copies, not somewhere the player was, so they
  // never take a "Jump back in" slot; `target` is the save folder name.
  const places = destinations
    .filter(item => byId.has(item.profile) && !(item.kind === "world" && isRestoredWorld(item.target)))
    .slice(0, 8);

  return <div className="space-y-8">
    <section aria-labelledby="jump-back" className="space-y-3">
      <h1 id="jump-back" className="launcher-heading text-3xl">Jump back in</h1>
      {error && <p role="alert" className="text-sm text-muted">{error}</p>}
      {!pending && !places.length && !error && <p className="text-sm text-muted">Your recent worlds and servers will appear here.</p>}
      <div className="grid gap-3 sm:grid-cols-2">
        {places.map(item => {
          const profile = byId.get(item.profile)!;
          const Icon = item.kind === "world" ? Globe : Server;
          return <button type="button" key={JSON.stringify([item.profile, item.kind, item.target])}
            className="flex min-w-0 items-center gap-3 rounded-xl border border-border bg-surface p-3 text-left hover:bg-elevated"
            onClick={() => item.kind === "world" ? play(profile, item.target) : play(profile, undefined, item.target)}>
            {item.icon ? <img src={item.icon} alt="" className="size-10 shrink-0 rounded-lg object-cover" />
              : <span className="grid size-10 shrink-0 place-items-center rounded-lg bg-elevated text-muted"><Icon size={18} /></span>}
            <span className="min-w-0 flex-1">
              <span className="block truncate text-sm font-semibold">{item.name}</span>
              <span className="block truncate text-xs text-muted">{item.kind === "world" ? "World" : "Server"} · {profile.name}</span>
            </span>
            <Play size={14} aria-hidden="true" />
          </button>;
        })}
      </div>
    </section>
    <section aria-labelledby="recent-profiles" className="space-y-3">
      <div className="flex items-center justify-between gap-3">
        <h2 id="recent-profiles" className="launcher-heading text-2xl">Recent profiles</h2>
        <button type="button" onClick={openProfiles} className="rounded-lg bg-elevated px-3 py-2 text-xs">All profiles</button>
      </div>
      {!recent.length && <p className="text-sm text-muted">Profiles you play will appear here.</p>}
      <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
        {recent.map(profile => <article key={profile.id} className="relative isolate overflow-hidden rounded-xl border border-border bg-surface p-4 hover:bg-elevated">
          <div aria-hidden="true" className="pointer-events-none absolute inset-0 z-0 overflow-hidden rounded-xl">
            <img src={profileBanner(profile)} alt="" className="absolute inset-0 size-full object-cover object-center" />
            <div className="absolute inset-0 bg-gradient-to-b from-[#1011138c] to-[#101113df]" />
          </div>
          <button type="button" aria-label={`Open ${profile.name}`} onClick={() => openProfile(profile)}
            className="absolute inset-0 z-10 rounded-xl focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent" />
          <div className="pointer-events-none relative z-10 flex items-center gap-2">
            <ProfileIcon icon={profile.icon} />
            <span className="min-w-0 flex-1">
              <h3 className={`truncate text-sm font-semibold text-white`}>{profile.name}</h3>
              <span className={`block truncate text-xs capitalize text-white/80`}>
                {profile.mc_version} · {profile.horizon ? "Rust Edition" : profile.loader === "none" ? "Vanilla" : profile.loader}
              </span>
            </span>
          </div>
          <button type="button" aria-label={`Play ${profile.name}`} onClick={() => play(profile)}
            className="pointer-events-auto relative z-20 mt-3 rounded-lg bg-accent px-3 py-1.5 text-xs text-accent-fg">Play</button>
        </article>)}
      </div>
    </section>
    <MinecraftNotice />
  </div>;
}
