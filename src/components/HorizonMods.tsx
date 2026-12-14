import { useState } from "react";

export type Hit = {
  id: string; title: string; summary: string; author: string; about?: string[];
  icon?: string; downloads?: number; stars?: number; categories?: string[];
  license?: string; support?: string; reason?: string;
};
export type CatalogueAction = "Install" | "Installed" | "Update" | "Checking…" | "Retry" | "Retry status";

export function ModIcon({ icon, title, large = false }: { icon?: string; title: string; large?: boolean }) {
  const [failed, setFailed] = useState("");
  const size = large ? "size-16 text-xl" : "size-10 text-sm";
  return <span className={size + " grid shrink-0 place-items-center rounded-xl bg-surface font-semibold text-muted"} aria-hidden="true">
    {icon && icon !== failed
      ? <img alt="" src={icon} loading="lazy" decoding="async" referrerPolicy="no-referrer"
          className="size-full rounded-xl object-contain" onError={() => setFailed(icon)} />
      : title.slice(0, 1).toUpperCase()}
  </span>;
}

const control = "rounded-lg border border-border bg-elevated px-3 py-2 text-sm disabled:opacity-50";
const compact = new Intl.NumberFormat(undefined, { notation: "compact", maximumFractionDigits: 1 });

export function HorizonMods({ hits, actions, apply }: {
  hits: Hit[]; actions: Map<string, CatalogueAction>; apply: (hit: Hit, action: CatalogueAction) => void;
}) {
  const [sort, setSort] = useState("match");
  const [category, setCategory] = useState("");
  const [selected, setSelected] = useState("");
  const categories = [...new Set(hits.flatMap(hit => hit.categories ?? []))].sort();
  const filter = categories.includes(category) ? category : "";
  const rows = hits.filter(hit => !filter || hit.categories?.includes(filter));
  if (sort === "downloads") rows.sort((a,b) => (b.downloads ?? 0) - (a.downloads ?? 0));
  if (sort === "name") rows.sort((a,b) => a.title.localeCompare(b.title));
  const current = rows.find(hit => hit.id === selected) ?? rows[0];
  if (!current) return null;

  function button(hit: Hit) {
    const action = actions.get(hit.id) ?? "Checking…";
    return <button type="button" className={control} disabled={action === "Installed" || action === "Checking…"}
      aria-label={action + " " + hit.title} onClick={() => apply(hit, action)}>{action}</button>;
  }
  return <div className="grid items-start gap-3 lg:grid-cols-[minmax(0,1fr)_minmax(15rem,31%)]">
    <div className="min-w-0 space-y-2">
      <div className="flex flex-wrap items-center gap-2">
        <select aria-label="Sort results" className={control} value={sort} onChange={e => setSort(e.target.value)}>
          <option value="match">Best match</option><option value="downloads">Downloads</option><option value="name">Name</option>
        </select>
        {!!categories.length && <select className={control} value={filter} aria-label="Filter results by category" onChange={e => setCategory(e.target.value)}>
          <option value="">All categories</option>
          {categories.map(c => <option key={c}>{c}</option>)}
        </select>}
        <span className="text-xs text-muted">{rows.length} shown</span>
      </div>
      <ul className="max-h-[55vh] space-y-1 overflow-y-auto">
        {rows.map(hit => <li key={hit.id} className={"flex items-center gap-2 rounded-xl border p-2 " +
          (hit === current ? "border-accent bg-elevated" : "border-transparent hover:bg-elevated")}>
          <button type="button" aria-pressed={hit === current} onClick={() => setSelected(hit.id)}
            className="flex min-w-0 flex-1 items-center gap-3 text-left">
            <ModIcon {...hit} />
            <span className="min-w-0 flex-1">
              <span className="block truncate text-sm font-semibold">{hit.title} <span className="text-xs font-normal text-muted">{hit.author}</span></span>
              <span className="block truncate text-xs text-muted">{hit.summary}</span>
            </span>
            {hit.downloads != null && <span className="hidden text-xs text-muted sm:block">{compact.format(hit.downloads)}</span>}
          </button>
          {button(hit)}
        </li>)}
      </ul>
    </div>
    <aside aria-label="Mod details" className="space-y-3 rounded-2xl bg-elevated p-4 text-sm [overflow-wrap:anywhere]">
      <ModIcon {...current} large />
      <h3 className="text-lg font-semibold">{current.title}</h3>
      <p className="text-xs text-muted">{[current.author, current.license].filter(Boolean).join(" · ")}</p>
      <p>{current.summary}</p>
      {current.about?.map((line,i) => <p key={i} className="text-xs text-muted">{line}</p>)}
      {current.support && <p>{current.support}</p>}
      {current.reason && <p className="text-xs text-muted">{current.reason}</p>}
      <p className="text-xs text-muted">{[current.downloads != null && current.downloads.toLocaleString() + " downloads",
        current.stars ? current.stars.toLocaleString() + " GitHub stars" : ""].filter(Boolean).join(" · ")}</p>
      {button(current)}
    </aside>
  </div>;
}
