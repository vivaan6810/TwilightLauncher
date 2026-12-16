/**
 * The force-stop control: a red circle with a filled square in the middle.
 *
 * It is the only way to close a game the launcher started, so it is deliberately
 * not the play button recoloured — it is a different shape in a colour that never
 * appears anywhere else in the launcher. While the stop is in flight it stays
 * visible and disabled instead of disappearing, so a double press cannot send a
 * second stop to a process that is already going away.
 */
export function StopButton({ name, stopping, size = 34, onClick }: {
  name: string;
  stopping?: boolean;
  size?: number;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      aria-label={stopping ? `Stopping ${name}` : `Force stop ${name}`}
      title={stopping ? `Stopping ${name}…` : `Force stop ${name}`}
      disabled={stopping}
      onClick={(event) => {
        event.stopPropagation();
        onClick();
      }}
      className="grid shrink-0 place-items-center rounded-full text-red-500 transition-colors hover:bg-red-500/10 hover:text-red-400 disabled:opacity-60"
      style={{ width: size, height: size }}
    >
      <svg
        viewBox="0 0 24 24"
        width={size}
        height={size}
        aria-hidden="true"
        className={stopping ? "motion-safe:animate-pulse" : undefined}
      >
        <circle cx="12" cy="12" r="10.25" fill="none" stroke="currentColor" strokeWidth="1.5" />
        <rect x="8.5" y="8.5" width="7" height="7" rx="1.25" fill="currentColor" />
      </svg>
    </button>
  );
}
