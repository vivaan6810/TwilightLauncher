import { randomId } from "./randomId";
/**
 * Serialize a read-modify-write of `localStorage` across windows.
 *
 * `navigator.locks` only exists in a secure context. A launcher serving the UI
 * from a custom protocol, or a browser preview over plain http, has no Web
 * Locks at all — and without them two windows read the same value, each merges
 * its own change, and the later write drops the earlier one.
 *
 * Without locks, a short-lived record in `localStorage` serializes the work
 * instead: a writer claims the record, waits an instant to see whether another
 * writer overwrote it, and retries against the winner's value when it lost.
 */

const STALE_MS = 2000;
const TICK_MS = 20;
/** Contention is resolved in instants; a writer stuck this long gives up. */
const WAIT_MS = 4000;

function wait(ms: number): Promise<void> {
  return new Promise(resolve => setTimeout(resolve, ms));
}

function readStamp(key: string): number {
  try {
    return Number(localStorage.getItem(key) ?? 0) || 0;
  } catch {
    return 0;
  }
}

async function withFallbackLock<T>(
  name: string,
  task: () => T,
  deadline = Date.now() + WAIT_MS,
): Promise<T> {
  const stampKey = name + ".lock";
  const tokenKey = stampKey + ".token";
  const token = randomId();
  // Wait for the current holder to finish, or take over a record a window that
  // was closed mid-write left behind. The holder heartbeats its stamp while
  // it works (below), so a live holder never looks stale: only a record
  // nobody refreshed is taken over. If the deadline passes with the record
  // still held, fail rather than claim it underneath the holder.
  let free = false;
  while (Date.now() < deadline) {
    const held = readStamp(stampKey);
    if (!held || Date.now() - held > STALE_MS) { free = true; break; }
    await wait(TICK_MS);
  }
  if (!free) throw new Error("Another Twilight window is saving right now. Try again in a moment.");
  try {
    localStorage.setItem(stampKey, String(Date.now()));
    localStorage.setItem(tokenKey, token);
  } catch {
    // Without storage there is no record to keep and nothing to protect; the
    // write the caller is about to make fails with its own error.
    return task();
  }
  await wait(TICK_MS);
  if (localStorage.getItem(tokenKey) !== token) {
    // Another window claimed the record first and its merged value is the one
    // that must survive, so this write has to wait for the next round instead
    // of overwriting it.
    if (Date.now() < deadline) return withFallbackLock(name, task, deadline);
    throw new Error("Another Twilight window is saving right now. Try again in a moment.");
  }
  // Keep the stamp fresh while the task runs, so the stale-takeover above
  // only ever collects records from holders that are actually gone.
  const heartbeat = setInterval(() => {
    try {
      if (localStorage.getItem(tokenKey) === token) {
        localStorage.setItem(stampKey, String(Date.now()));
      }
    } catch { /* Storage vanished mid-write; the release below still runs. */ }
  }, STALE_MS / 4);
  try {
    return await task();
  } finally {
    clearInterval(heartbeat);
    if (localStorage.getItem(tokenKey) === token) {
      localStorage.removeItem(stampKey);
      localStorage.removeItem(tokenKey);
    }
  }
}

/** Run `task` while holding the cross-window lock `name`. */
export function withStorageLock<T>(name: string, task: () => T): Promise<T> {
  const locks = typeof navigator === "undefined" ? undefined : navigator.locks;
  return locks ? locks.request(name, () => task()) : withFallbackLock(name, task);
}
