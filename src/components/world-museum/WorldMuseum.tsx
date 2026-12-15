import { useEffect, useRef } from "react";
import type { Profile } from "../../types/launcher";
import type { ProfileWorld, WorldSave } from "../../lib/bridge";
import { RepoIcon } from "../RepoIcon";

/** The two ways into the museum: a profile's Java world, or a Java backup. */
export type MuseumEntry =
  | { kind: "world"; profile: Profile; world: ProfileWorld }
  | { kind: "backup"; save: WorldSave };

const button = "inline-flex min-h-11 items-center gap-2 rounded-xl bg-elevated px-3 py-2 text-xs sm:min-h-9";

function Fact({ label, value }: { label: string; value: string }) {
  return (
    <div className="min-w-0">
      <dt className="text-xs text-muted">{label}</dt>
      <dd className="break-words text-sm">{value}</dd>
    </div>
  );
}

export function WorldMuseum({ entry, onBack }: { entry: MuseumEntry; onBack: () => void }) {
  const back = useRef<HTMLButtonElement>(null);
  useEffect(() => { back.current?.focus(); }, []);
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      onBack();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onBack]);

  const title = entry.kind === "world" ? entry.world.name : entry.save.world;
  const icon = entry.kind === "world" ? entry.world.icon : null;
  const source = entry.kind === "world"
    ? `Instance world · ${entry.profile.name}`
    : `Backup · ${entry.save.profile}`;
  // A backup's ZIP metadata names the profile but not the edition it came from,
  // so only an instance world can claim to be Minecraft Java.
  const edition = entry.kind === "world" ? `Minecraft Java ${entry.profile.mc_version}` : null;
  const date = entry.kind === "world" ? entry.world.modified_at : entry.save.created_at;
  const dateLabel = entry.kind === "world" ? "Last modified" : "Backed up";

  return <section aria-label="World Museum" className="max-w-3xl space-y-4">
    <header className="flex flex-wrap items-center gap-3">
      <button ref={back} type="button" className={button} onClick={onBack}>
        <span aria-hidden="true">←</span>Back
      </button>
      <p className="ml-auto rounded-full bg-elevated px-3 py-1 text-xs text-muted">Read-only</p>
    </header>
    <div className="space-y-4 rounded-2xl border border-border bg-surface p-5">
      <div className="flex items-center gap-4">
        {icon
          ? <img className="size-16 shrink-0 rounded-xl object-cover" src={icon} alt="" />
          : <span className="grid size-16 shrink-0 place-items-center rounded-xl bg-elevated text-muted"><RepoIcon name="world" className="size-8" /></span>}
        <div className="min-w-0">
          <h1 className="launcher-heading break-words text-2xl">{title}</h1>
          <p className="mt-1 break-words text-sm text-muted">{source}</p>
        </div>
      </div>
      <dl className="grid gap-3 sm:grid-cols-2">
        {edition && <Fact label="Edition" value={edition} />}
        <Fact label={dateLabel} value={date ? new Date(date).toLocaleString() : "Not recorded"} />
      </dl>
      <p className="text-xs text-muted">
        Twilight reads this world without changing it. The save files stay exactly where Minecraft keeps them.
      </p>
    </div>
  </section>;
}
