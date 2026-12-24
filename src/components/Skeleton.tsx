export function Skeleton({ label, rows = 3, grid = false }: { label: string; rows?: number; grid?: boolean }) {
  return <div role="status" aria-label={`Loading ${label}`} className={`grid w-full gap-3 ${grid ? "sm:grid-cols-2" : ""}`}>
    {Array.from({length: rows}, (_, i) => <div key={i} aria-hidden="true"
      className="flex items-center gap-3 rounded-2xl bg-surface p-4 motion-safe:animate-pulse">
      <div className="size-10 rounded-xl bg-elevated" />
      <div className="flex-1 space-y-2">
        <div className="h-3 w-1/3 rounded bg-elevated" />
        <div className="h-2 w-2/3 rounded bg-elevated" />
      </div>
    </div>)}
  </div>;
}
