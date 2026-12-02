import { useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { isTauriDesktop } from "../lib/bridge";

type Visit = { profile: string; kind: string; name: string; start: number; end: number };
const categories = [
  ["world", "Worlds", "rgb(var(--tw-accent-rgb))"], ["server", "Servers", "#938aa0"],
  ["realm", "Realms", "#b49d78"], ["other", "Menu / unidentified", "#687276"],
] as const;

function duration(seconds: number) {
  if (seconds < 60) return seconds ? seconds + "s" : "0m";
  const minutes = Math.floor(seconds / 60);
  return minutes >= 60 ? Math.floor(minutes / 60) + "h " + minutes % 60 + "m" : minutes + "m";
}

function summarize(visits: Visit[], now: Date) {
  const today = new Date(now.getFullYear(), now.getMonth(), now.getDate());
  const monday = new Date(today);
  monday.setDate(today.getDate() - (today.getDay() + 6) % 7);
  const days = Array.from({length: 7}, (_, i) => {
    const start = new Date(monday); start.setDate(monday.getDate() + i);
    const end = new Date(start); end.setDate(start.getDate() + 1);
    return {date: start, from: +start / 1000, to: +end / 1000, seconds: 0};
  });
  const totals = new Map<string, number>();
  const places = new Map<string, {kind:string; name:string; seconds:number}>();
  for (const visit of visits) {
    const seconds = Math.max(0, visit.end - visit.start);
    if (!seconds) continue;
    totals.set(visit.kind, (totals.get(visit.kind) ?? 0) + seconds);
    if (visit.kind !== "other") {
      const key = JSON.stringify([visit.kind, visit.kind === "world" ? visit.profile : "", visit.name]);
      const place = places.get(key) ?? {kind:visit.kind, name:visit.name, seconds:0};
      place.seconds += seconds; places.set(key, place);
    }
    for (const day of days) day.seconds += Math.max(0, Math.min(day.to,visit.end) - Math.max(day.from,visit.start));
  }
  return {days, today:days[(today.getDay()+6)%7].seconds, week:days.reduce((n,d)=>n+d.seconds,0),
    total:Array.from(totals.values()).reduce((a,b)=>a+b,0), totals,
    places:Array.from(places.values()).sort((a,b)=>b.seconds-a.seconds)};
}

export function Statistics() {
  const [visits, setVisits] = useState<Visit[]>([]);
  const [error, setError] = useState("");
  const [time, setTime] = useState(Date.now);
  useEffect(() => {
    let mounted = true;
    let timer: number;
    async function refresh() {
      try {
        const rows = isTauriDesktop() ? await invoke<Visit[]>("play_history") : [];
        if (mounted) { setVisits(rows); setTime(Date.now()); setError(""); }
      } catch (e) { if (mounted) setError(String(e)); }
      if (mounted) timer = window.setTimeout(refresh, 30000);
    }
    void refresh();
    return () => { mounted = false; clearTimeout(timer); };
  }, []);
  const stats = useMemo(()=>summarize(visits,new Date(time)),[visits,time]);
  const max = Math.max(1,...stats.days.map(d=>d.seconds));
  let offset = 0;
  const arcs = categories.map(([id,,color])=>{
    const start = offset;
    offset += stats.total ? (stats.totals.get(id) ?? 0) / stats.total * 100 : 0;
    return color + " " + start + "% " + offset + "%";
  });
  return <section className="space-y-5">
    <h1 className="launcher-heading text-3xl">Statistics</h1>
    {error && <p role="alert">{error}</p>}
    <div className="rounded-2xl bg-surface p-5">
      <div className="flex flex-wrap items-baseline justify-between gap-2"><h2 className="font-semibold">This week</h2>
        <p className="text-sm text-muted">Today <b className="text-fg">{duration(stats.today)}</b> · Week <b className="text-fg">{duration(stats.week)}</b></p></div>
      <div className="mt-6 grid grid-cols-7 gap-1 text-center text-xs">
        {stats.days.map(d=><div key={d.from}>
          <div className="flex h-36 flex-col items-center justify-end gap-1"><span>{duration(d.seconds)}</span>
            <div className="w-3/5 max-w-12 rounded-t-md bg-accent" style={{height:Math.max(2,d.seconds/max*108)}} /></div>
          <span className="text-muted">{d.date.toLocaleDateString(undefined,{weekday:"short"})}</span>
        </div>)}
      </div>
    </div>
    <div className="grid gap-5 md:grid-cols-[minmax(200px,1fr)_2fr]">
      <div className="space-y-4 rounded-2xl bg-surface p-5"><h2 className="font-semibold">All playtime</h2>
        <div aria-hidden="true" className="mx-auto aspect-square w-32 rounded-full" style={{background:stats.total ? "conic-gradient("+arcs.join(",")+")" : "rgb(var(--tw-elevated-rgb))"}}/>
        {categories.map(([id,label,color])=><div key={id} className="flex items-center gap-2 text-sm"><i className="size-2 rounded-full" style={{background:color}}/>{label}<span className="ml-auto">{duration(stats.totals.get(id)??0)}</span></div>)}
      </div>
      <div className="rounded-2xl bg-surface p-5"><h2 className="mb-4 font-semibold">Places played</h2>
        {stats.places.length===0 && <p className="text-sm text-muted">Worlds, servers and Realms appear here as Minecraft identifies them during play.</p>}
        {stats.places.map((place,i)=><div key={i} className="flex items-center justify-between gap-3 py-2 text-sm">
          <div className="min-w-0"><p className="break-words">{place.name}</p><span className="text-xs capitalize text-muted">{place.kind}</span></div><span className="shrink-0">{duration(place.seconds)}</span></div>)}
      </div>
    </div>
  </section>;
}
