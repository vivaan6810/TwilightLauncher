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
const RETRIES = 25;
const TICK_MS = 20;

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

async function withFallbackLock<T>(name: string, task: () => T, attempt = 0): Promise<T> {
  const stampKey = name + ".lock";
  const tokenKey = stampKey + ".token";
  const token = crypto.randomUUID();
  // Wait for the current holder to finish, or take over a record a window that
  // was closed mid-write left behind.
  for (let waited = 0; waited < STALE_MS; waited += TICK_MS) {
    const held = readStamp(stampKey);
    if (!held || Date.now() - held > STALE_MS) break;
    await wait(TICK_MS);
  }
  localStorage.setItem(stampKey, String(Date.now()));
  localStorage.setItem(tokenKey, token);
  await wait(TICK_MS);
  if (localStorage.getItem(tokenKey) !== token) {
    return attempt < RETRIES ? withFallbackLock(name, task, attempt + 1) : task();
  }
  try {
    return task();
  } finally {
    if (localStorage.getItem(tokenKey) === token) localStorage.removeItem(stampKey);
  }
}

/** Run `task` while holding the cross-window lock `name`. */
export function withStorageLock<T>(name: string, task: () => T): Promise<T> {
  const locks = typeof navigator === "undefined" ? undefined : navigator.locks;
  return locks ? locks.request(name, () => task()) : withFallbackLock(name, task);
}
