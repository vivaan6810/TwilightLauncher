import { useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { isTauriDesktop } from "../lib/bridge";
import type { Profile } from "../types/launcher";

type Visit = { profile: string; kind: string; name: string; start: number; end: number };
type Day = { date: Date; from: number; to: number; seconds: number; places: Map<string, Place> };
type Place = { profile: string; kind: string; name: string; seconds: number };


function duration(seconds: number) {
  if (seconds < 60) return seconds ? seconds + "s" : "0m";
  const minutes = Math.floor(seconds / 60);
  return minutes >= 60 ? Math.floor(minutes / 60) + "h " + minutes % 60 + "m" : minutes + "m";
}

function summarize(visits: Visit[], now: Date) {
  const today = new Date(now.getFullYear(), now.getMonth(), now.getDate());
  const monday = new Date(today);
  monday.setDate(today.getDate() - (today.getDay() + 6) % 7);
  const days: Day[] = Array.from({ length: 7 }, (_, index) => {
    const start = new Date(monday);
    start.setDate(monday.getDate() + index);
    const end = new Date(start);
    end.setDate(start.getDate() + 1);
    return { date: start, from: +start / 1000, to: +end / 1000, seconds: 0, places: new Map() };
  });
  let total = 0;
  const places = new Map<string, Place>();

  for (const visit of visits) {
    const seconds = Math.max(0, visit.end - visit.start);
    if (!seconds) continue;
    total += seconds;

    const placeKey = JSON.stringify([visit.profile, visit.kind, visit.name]);
    if (visit.kind !== "other") {
      const place = places.get(placeKey) ?? { profile: visit.profile, kind: visit.kind, name: visit.name, seconds: 0 };
      place.seconds += seconds;
      places.set(placeKey, place);
    }

    for (const day of days) {
      const overlap = Math.max(0, Math.min(day.to, visit.end) - Math.max(day.from, visit.start));
      if (!overlap) continue;
      day.seconds += overlap;
      if (visit.kind !== "other") {
        const dayPlace = day.places.get(placeKey) ?? { profile: visit.profile, kind: visit.kind, name: visit.name, seconds: 0 };
        dayPlace.seconds += overlap;
        day.places.set(placeKey, dayPlace);
      }
    }
  }

  return {
    days,
    total,
    places: Array.from(places.values()).sort((a, b) => b.seconds - a.seconds),
    today: days[(today.getDay() + 6) % 7].seconds,
    week: days.reduce((sum, day) => sum + day.seconds, 0),
  };
}

export default function Statistics({ profile }: { profile: Profile }) {
  const [pending, setPending] = useState(true);
  const [visits, setVisits] = useState<Visit[]>([]);
  const [error, setError] = useState("");
  const [time, setTime] = useState(Date.now);
  const [selectedDayFrom, setSelectedDayFrom] = useState<number | null>(null);
  useEffect(() => {
    let mounted = true;
    let timer: number;
    let refreshing = false;
    async function refresh() {
      clearTimeout(timer);
      if (!mounted || document.hidden || refreshing) return;
      refreshing = true;
      try {
        const rows = isTauriDesktop() ? await invoke<Visit[]>("play_history", {profileId: profile.id}) : [];
        if (mounted) { setVisits(rows.filter(row => row.profile === profile.id)); setTime(Date.now()); setError(""); }
      } catch (cause) { if (mounted) setError(String(cause)); }
      refreshing = false;
      if (mounted) setPending(false);
      if (mounted && !document.hidden) timer = window.setTimeout(refresh, 30000);
    }
    void refresh();
    document.addEventListener("visibilitychange", refresh);
    return () => { document.removeEventListener("visibilitychange", refresh); mounted = false; clearTimeout(timer); };
  }, [profile.id]);

  const stats = useMemo(() => summarize(visits, new Date(time)), [visits, time]);
  const selected = stats.days.find(day => day.from === selectedDayFrom);
  const places = selected ? [...selected.places.values()].sort((a,b) => b.seconds - a.seconds) : stats.places;
  const peak = Math.max(1, ...stats.days.map(day => day.seconds));
  const imported = profile.imported_seconds ?? 0;
  if (pending) return <p role="status">Loading playtime…</p>;
  if (error) return <p role="alert">{error}</p>;
  return <section className="space-y-6">
    <h2 className="launcher-heading text-2xl">Statistics</h2>
    <dl className="grid grid-cols-3 gap-3">
      {Object.entries({"Total playtime": stats.total + imported, "This week": stats.week, Today: stats.today}).map(([label,value]) =>
        <div className="rounded-xl bg-surface p-4" key={label}>
          <dt className="text-xs text-muted">{label}</dt><dd className="mt-2 text-2xl font-semibold tabular-nums">{duration(value)}</dd>
        </div>)}
    </dl>
    {imported > 0 && <p className="text-xs text-muted">Total includes {duration(imported)} imported without a daily breakdown.</p>}
    <div className="grid gap-4 lg:grid-cols-2">
      <div className="rounded-2xl bg-surface p-5">
        <h3 className="font-semibold">Weekly activity</h3>
        <div className="mt-4 grid grid-cols-7 gap-2">
          {stats.days.map(day => <button key={day.from} aria-pressed={selected === day}
            onClick={() => setSelectedDayFrom(selected === day ? null : day.from)}
            className="grid min-w-0 grid-rows-[auto_8rem_auto] gap-2 rounded-lg py-2 text-xs hover:bg-elevated aria-pressed:bg-elevated">
            <span>{duration(day.seconds)}</span>
            <span className="mx-auto flex w-4 items-end rounded bg-elevated">
              <span className="w-full rounded bg-accent" style={{height: (100 * day.seconds / peak) + "%"}}/>
            </span>
            {day.date.toLocaleDateString(undefined, {weekday:"short"})}
          </button>)}
        </div>
      </div>
      <div className="rounded-2xl bg-surface p-5">
        <h3 className="font-semibold">Worlds, servers and realms</h3>
        <p className="mt-1 text-xs text-muted">{selected ? selected.date.toLocaleDateString() : "All recorded activity"}</p>
        {!places.length && <p className="mt-6 text-sm text-muted">No visits recorded for this period.</p>}
        <ul className="mt-3 max-h-56 divide-y divide-border overflow-auto">
          {places.map(place => <li key={JSON.stringify([place.kind,place.name])} className="flex items-center justify-between gap-3 py-3 text-sm">
            <span className="min-w-0 break-words">{place.name}<span className="block text-xs capitalize text-muted">{place.kind}</span></span>
            <span className="shrink-0 tabular-nums">{duration(place.seconds)}</span>
          </li>)}
        </ul>
      </div>
    </div>
  </section>;
}
