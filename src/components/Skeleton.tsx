/** Placeholder for the Modrinth result grid: one card per expected hit, shaped
 *  like the real result (icon, title, author, description, chips, action). */
export function Skeleton({ label, rows = 6 }: { label: string; rows?: number }) {
  return (
    <div role="status" aria-label={`Loading ${label}`} className="grid grid-cols-1 gap-3 md:grid-cols-2">
      {Array.from({ length: rows }, (_, index) => (
        <div key={index} className="flex items-start justify-between gap-4 rounded-2xl bg-surface p-4">
          <div className="flex min-w-0 flex-1 items-start gap-3.5">
            <span aria-hidden="true" className="skeleton size-11 shrink-0 rounded-xl" />
            <div className="min-w-0 flex-1 space-y-2">
              <span aria-hidden="true" className="skeleton h-3 w-2/5" />
              <span aria-hidden="true" className="skeleton h-2 w-1/4" />
              <span aria-hidden="true" className="skeleton h-2 w-full" />
              <span aria-hidden="true" className="skeleton h-2 w-3/4" />
              <div className="flex gap-1.5 pt-0.5">
                <span aria-hidden="true" className="skeleton h-4 w-12 rounded" />
                <span aria-hidden="true" className="skeleton h-4 w-10 rounded" />
              </div>
            </div>
          </div>
          <span aria-hidden="true" className="skeleton h-7 w-16 shrink-0 rounded-lg" />
        </div>
      ))}
    </div>
  );
}
