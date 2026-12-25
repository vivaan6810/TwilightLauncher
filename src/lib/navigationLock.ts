/**
 * One latch for the launcher's screen router.
 *
 * A screen that holds unsaved work raises it, and `setScreen` in App refuses to
 * move while it is up. Every route out — the dock, the Home button, the command
 * palette and its commands, a shortcut — ends in that one call, so none of them
 * can throw the work away by going around a screen's own guard. The screen that
 * raised the latch owns the answer (save, discard, or keep editing) and clears
 * it before replaying the navigation it held back.
 */
let holds = 0;

/** Raises the latch; call the returned function once, when the work is gone. */
export function holdNavigation(): () => void {
  holds += 1;
  let released = false;
  return () => {
    if (released) return;
    released = true;
    holds = Math.max(0, holds - 1);
  };
}

export function navigationHeld(): boolean {
  return holds > 0;
}

/**
 * Drops every hold at once, for a screen that has just answered for its work and
 * is replaying the navigation it was holding back. Unmount cleanups run after
 * that replay and their releases are ignored, so the count cannot go negative.
 */
export function clearNavigationHolds(): void {
  holds = 0;
}
