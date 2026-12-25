import { useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { isTauriDesktop } from "../lib/bridge";
import type { Profile } from "../types/launcher";

type Visit = { profile: string; kind: string; name: string; start: number; end: number };
type Day = { date: Date; from: number; to: number; seconds: number; instances: Map<string, number>; places: Map<string, Place> };
type Place = { profile: string; kind: string; name: string; seconds: number };

const palette = ["#8bd5ca", "#c6a0f6", "#f5a97f", "#eed49f", "#8aadf4", "#ed8796", "#a6da95", "#91d7e3", "#f0c6c6"];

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
    return { date: start, from: +start / 1000, to: +end / 1000, seconds: 0, instances: new Map(), places: new Map() };
  });
  const instances = new Map<string, number>();
  const places = new Map<string, Place>();

  for (const visit of visits) {
    const seconds = Math.max(0, visit.end - visit.start);
    if (!seconds) continue;
    instances.set(visit.profile, (instances.get(visit.profile) ?? 0) + seconds);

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
      day.instances.set(visit.profile, (day.instances.get(visit.profile) ?? 0) + overlap);
      if (visit.kind !== "other") {
        const dayPlace = day.places.get(placeKey) ?? { profile: visit.profile, kind: visit.kind, name: visit.name, seconds: 0 };
        dayPlace.seconds += overlap;
        day.places.set(placeKey, dayPlace);
      }
    }
  }

  return {
    days,
    instances,
    places: Array.from(places.values()).sort((a, b) => b.seconds - a.seconds),
    today: days[(today.getDay() + 6) % 7].seconds,
    week: days.reduce((sum, day) => sum + day.seconds, 0),
    total: Array.from(instances.values()).reduce((sum, seconds) => sum + seconds, 0),
  };
}

function donutPath(start: number, end: number) {
  const point = (radius: number, ratio: number) => {
    const angle = ratio * Math.PI * 2 - Math.PI / 2;
    return [80 + radius * Math.cos(angle), 80 + radius * Math.sin(angle)];
  };
  const [outerStartX, outerStartY] = point(68, start);
  const [outerEndX, outerEndY] = point(68, end);
  const [innerEndX, innerEndY] = point(39, end);
  const [innerStartX, innerStartY] = point(39, start);
  const largeArc = end - start > 0.5 ? 1 : 0;
  return `M ${outerStartX} ${outerStartY} A 68 68 0 ${largeArc} 1 ${outerEndX} ${outerEndY} L ${innerEndX} ${innerEndY} A 39 39 0 ${largeArc} 0 ${innerStartX} ${innerStartY} Z`;
}

export function Statistics({ profiles }: { profiles: Profile[] }) {
  const [pending, setPending] = useState(true);
  const [visits, setVisits] = useState<Visit[]>([]);
  const [error, setError] = useState("");
  const [time, setTime] = useState(Date.now);
  const [selectedInstance, setSelectedInstance] = useState<string | null>(null);
  const [selectedDayFrom, setSelectedDayFrom] = useState<number | null>(null);
  useEffect(() => {
    let mounted = true;
    let timer: number;
    async function refresh() {
      try {
        const rows = isTauriDesktop() ? await invoke<Visit[]>("play_history") : [];
        if (mounted) { setVisits(rows); setTime(Date.now()); setError(""); }
      } catch (cause) { if (mounted) setError(String(cause)); }
      if (mounted) setPending(false);
      if (mounted) timer = window.setTimeout(refresh, 30000);
    }
    void refresh();
    return () => { mounted = false; clearTimeout(timer); };
  }, []);

  const stats = useMemo(() => summarize(visits, new Date(time)), [visits, time]);
  const profileNames = useMemo(() => new Map(profiles.map(profile => [profile.id, profile.name])), [profiles]);
  const instanceIds = useMemo(() => Array.from(stats.instances.keys()).sort((a, b) =>
    (profileNames.get(a) ?? a).localeCompare(profileNames.get(b) ?? b)), [stats.instances, profileNames]);
  const colors = useMemo(() => new Map(instanceIds.map((id, index) => [
    id,
    index < palette.length ? palette[index] : `hsl(${(index * 137.508) % 360} 68% 68%)`,
  ])), [instanceIds]);
  const selectedDay = stats.days.find(day => day.from === selectedDayFrom) ?? null;
  const pieInstances = selectedDay ? selectedDay.instances : stats.instances;
  const pieTotal = selectedDay ? selectedDay.seconds : stats.total;
  const pieInstanceIds = Array.from(pieInstances.keys()).sort((a, b) =>
    (profileNames.get(a) ?? a).localeCompare(profileNames.get(b) ?? b));
  const selectedName = selectedInstance ? profileNames.get(selectedInstance) ?? selectedInstance : null;
  const selectedTotal = selectedInstance ? pieInstances.get(selectedInstance) ?? 0 : pieTotal;
  const placesInScope = selectedDay ? Array.from(selectedDay.places.values()) : stats.places;
  const filteredPlaces = (selectedInstance ? placesInScope.filter(place => place.profile === selectedInstance) : placesInScope)
    .sort((a, b) => b.seconds - a.seconds);
  const maxDay = Math.max(1, ...stats.days.map(day => day.seconds));
  const selectInstance = (id: string) => setSelectedInstance(current => current === id ? null : id);

  let pieOffset = 0;
  const pieSegments = pieInstanceIds.map(id => {
    const seconds = pieInstances.get(id) ?? 0;
    const start = pieOffset;
    pieOffset += pieTotal ? seconds / pieTotal : 0;
    return { id, seconds, start, end: pieOffset, color: colors.get(id)! };
  });

  return <section className="space-y-5">
    <h1 className="launcher-heading text-3xl">Statistics</h1>
    {error && <p role="alert" className="text-sm text-red-300">Could not load play history: {error}</p>}
    {pending
      ? <p role="status" className="rounded-2xl bg-surface p-5 text-sm text-muted">Loading play history…</p>
      : <>
    <div className="rounded-2xl bg-surface p-5">
      <div className="flex flex-wrap items-baseline justify-between gap-2">
        <h2 className="font-semibold">This week</h2>
        <p className="text-sm text-muted">Today <b className="text-fg">{duration(stats.today)}</b> · Week <b className="text-fg">{duration(stats.week)}</b></p>
      </div>
      <div className="mt-6 grid grid-cols-7 gap-1 text-center text-xs">
        {stats.days.map(day => {
          const name = day.date.toLocaleDateString(undefined, { weekday: "long", month: "short", day: "numeric" });
          const dayProfiles = instanceIds.map(id => ({ id, seconds: day.instances.get(id) ?? 0 }))
            .filter(instance => instance.seconds > 0);
          return <div key={day.from} tabIndex={0} role="button" aria-pressed={selectedDayFrom === day.from}
            onClick={() => { setSelectedInstance(null); setSelectedDayFrom(current => current === day.from ? null : day.from); }}
            onKeyDown={event => { if (event.key === "Enter" || event.key === " ") { event.preventDefault(); setSelectedInstance(null); setSelectedDayFrom(current => current === day.from ? null : day.from); } }}
            aria-label={`${name}: ${duration(day.seconds)} total. Select to show this day’s instance breakdown.`}
            className={`group relative flex min-w-0 cursor-pointer flex-col items-center justify-end gap-1 rounded-lg outline-none focus-visible:ring-2 focus-visible:ring-accent ${selectedDayFrom === day.from ? "ring-1 ring-accent" : ""}`}>
            <span>{duration(day.seconds)}</span>
            <div className="flex h-28 w-3/5 max-w-12 flex-col-reverse justify-start overflow-hidden rounded-t-md bg-elevated">
              {dayProfiles.map(instance => <span key={instance.id} aria-hidden="true"
                style={{ height: `${instance.seconds / maxDay * 112}px`, backgroundColor: colors.get(instance.id) }} />)}
            </div>
            <span className="text-muted">{day.date.toLocaleDateString(undefined, { weekday: "short" })}</span>
            <div role="tooltip" className="pointer-events-none absolute bottom-full left-1/2 z-20 mb-2 hidden w-56 -translate-x-1/2 rounded-xl border border-border bg-elevated p-3 text-left shadow-xl group-hover:block group-focus:block">
              <p className="mb-2 font-semibold">{name} · {duration(day.seconds)}</p>
              {dayProfiles.length ? <ul className="space-y-1.5">
                {dayProfiles.map(instance => <li key={instance.id} className="flex items-center gap-2">
                  <i className="size-2 shrink-0 rounded-full" style={{ backgroundColor: colors.get(instance.id) }} />
                  <span className="min-w-0 flex-1 truncate">{profileNames.get(instance.id) ?? instance.id}</span>
                  <span className="shrink-0 text-muted">{duration(instance.seconds)}</span>
                </li>)}
              </ul> : <p className="text-muted">No playtime recorded.</p>}
            </div>
          </div>;
        })}
      </div>
      <p className="mt-2 text-center text-[11px] text-muted">Hover or focus a day for its breakdown; click a day to show that day in the instance chart.</p>
    </div>

    <div className="grid gap-5 md:grid-cols-[minmax(230px,0.9fr)_1.6fr]">
      <div className="space-y-4 rounded-2xl bg-surface p-5">
        <h2 className="font-semibold">{selectedDay ? `Playtime by instance · ${selectedDay.date.toLocaleDateString(undefined, { weekday: "short" })}` : "Playtime by instance"}</h2>
        <div className="relative mx-auto aspect-square w-40">
          <svg viewBox="0 0 160 160" role="group" aria-label={`${selectedDay ? "Daily" : "All-time"} playtime by instance`} className="size-full">
            {pieSegments.length === 1 ? <circle cx="80" cy="80" r="68" fill={pieSegments[0].color}
              role="button" tabIndex={0} aria-label={`Select ${profileNames.get(pieSegments[0].id) ?? pieSegments[0].id}: ${duration(pieSegments[0].seconds)}`}
              aria-pressed={selectedInstance === pieSegments[0].id}
              onClick={() => selectInstance(pieSegments[0].id)}
              onKeyDown={event => { if (event.key === "Enter" || event.key === " ") { event.preventDefault(); selectInstance(pieSegments[0].id); } }} />
              : pieSegments.map(segment => <path key={segment.id} d={donutPath(segment.start, segment.end)}
                fill={segment.color} stroke="rgb(var(--tw-surface-rgb))" strokeWidth="1.5"
                role="button" tabIndex={0}
                aria-label={`Select ${profileNames.get(segment.id) ?? segment.id}: ${duration(segment.seconds)}`}
                aria-pressed={selectedInstance === segment.id}
                onClick={() => selectInstance(segment.id)}
                onKeyDown={event => { if (event.key === "Enter" || event.key === " ") { event.preventDefault(); selectInstance(segment.id); } }} />)}
            <circle cx="80" cy="80" r="38" fill="rgb(var(--tw-surface-rgb))" pointerEvents="none" />
          </svg>
          <div className="pointer-events-none absolute inset-0 grid place-content-center px-10 text-center">
            <span className="truncate text-[10px] text-muted">{selectedName ?? (selectedDay ? selectedDay.date.toLocaleDateString(undefined, { weekday: "short" }) : "All time")}</span>
            <strong className="text-sm">{duration(selectedInstance ? selectedTotal : pieTotal)}</strong>
          </div>
        </div>
        {pieInstanceIds.length ? <div className="max-h-48 space-y-1 overflow-auto">
          {pieInstanceIds.map(id => <button key={id} type="button" aria-pressed={selectedInstance === id}
            onClick={() => selectInstance(id)}
            className="flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-left text-sm hover:bg-elevated aria-pressed:bg-elevated">
            <i className="size-2 shrink-0 rounded-full" style={{ backgroundColor: colors.get(id) }} />
            <span className="min-w-0 flex-1 truncate">{profileNames.get(id) ?? id}</span>
            <span className="shrink-0 text-muted">{duration(pieInstances.get(id) ?? 0)}</span>
          </button>)}
          {selectedInstance && <button type="button" onClick={() => setSelectedInstance(null)} className="px-2 py-1 text-xs text-accent hover:underline">Clear instance filter</button>}
        </div> : <p className="text-sm text-muted">Playtime by profile will appear here after you launch a game.</p>}
        {pieInstanceIds.length > 0 && <p className="text-[11px] text-muted">Click an instance color to see its worlds and servers.</p>}
      </div>

      <div className="rounded-2xl bg-surface p-5">
        <h2 className="mb-1 font-semibold">{selectedName ? `Places · ${selectedName}` : selectedDay ? `Places · ${selectedDay.date.toLocaleDateString(undefined, { weekday: "long" })}` : "Places played"}</h2>
        <p className="mb-3 text-xs text-muted">{selectedName
          ? `${duration(selectedTotal)}${selectedDay ? ` on ${selectedDay.date.toLocaleDateString(undefined, { weekday: "long" })}` : " all time"}`
          : selectedDay ? `All instance activity for ${selectedDay.date.toLocaleDateString(undefined, { weekday: "long" })}.` : "Select a day or instance in the charts to filter places."}</p>
        {!filteredPlaces.length && <p className="text-sm text-muted">Worlds, servers and Realms appear here as Minecraft identifies them during play.</p>}
        <div className="max-h-80 overflow-auto divide-y divide-border">
          {filteredPlaces.map((place, index) => <div key={`${place.profile}:${place.kind}:${place.name}:${index}`}
            className="flex items-center justify-between gap-3 py-2.5 text-sm">
            <div className="min-w-0">
              <p className="break-words">{place.name}</p>
              <span className="text-xs capitalize text-muted">{place.kind}{!selectedInstance ? ` · ${profileNames.get(place.profile) ?? place.profile}` : ""}</span>
            </div>
            <span className="shrink-0">{duration(place.seconds)}</span>
          </div>)}
        </div>
      </div>
    </div>
    </>}
  </section>;
}
