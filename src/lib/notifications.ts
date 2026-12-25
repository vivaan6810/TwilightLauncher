let serial = 0;
const uniqueId = () => Date.now() + "-" + ++serial;
export type Action = { label: string; run: () => unknown };
export type Tone = "info" | "success" | "error" | "warning";
/** Extra lines a toast can show: a bold title, a muted detail, a progress bar. */
export type ToastOptions = {
  title?: string;
  detail?: string;
  /** 0-100 draws the bar; leave it out for a plain card. */
  progress?: number;
  /** Keeps the toast on screen until it is closed. */
  sticky?: boolean;
  /** Picks the icon and the accent of the card: info, success, error, warning. */
  tone?: Tone;
};
export type ToastPatch = Partial<ToastOptions & { text: string }>;
/** Returns false once the card is gone, so the registry can drop the handle. */
type ToastHandle = ((patch: ToastPatch) => boolean) | undefined;
type ToastFn = (text: string, action: Action | undefined, tone: Tone | undefined, options?: ToastOptions) => ToastHandle;
type Notice = { id: string; text: string; time: number; unread: boolean; action?: Action; persistent?: boolean };
type Activity = { text: string; detail?: string; percent?: number; action?: Action };
const key = "twilight.alerts.v1";
function restore(): Notice[] {
  try {
    const items = JSON.parse(localStorage.getItem(key) || "[]");
    return items.filter((item: Notice) => item && typeof item.text === "string" &&
      typeof item.id === "string" && typeof item.time === "number").slice(0, 100)
      .map((item: Notice) => ({ ...item, action: undefined, persistent: true }));
  } catch { return []; }
}
let snapshot = { history: restore(), tasks: new Map<string, Activity>() };
const listeners = new Set<() => void>();
const toasts = new Set<ToastFn>();
/** Open toasts that can still be patched, e.g. a download that keeps moving. */
const live = new Map<string, ToastHandle>();
export const notifications = {
  read: () => snapshot,
  subscribe(fn: () => void) { listeners.add(fn); return () => { listeners.delete(fn); }; },
  onToast(fn: ToastFn) { toasts.add(fn); return () => { toasts.delete(fn); }; },
  dismiss(id?: string) { save(id ? snapshot.history.filter(n => n.id !== id) : []); },
  markRead() { if (snapshot.history.some(n => n.unread)) save(snapshot.history.map(n => ({ ...n, unread: false }))); },
};
function save(history: Notice[]) {
  snapshot = { ...snapshot, history };
  try {
    // Only explicitly approved summaries survive a restart. Never serialize callbacks or logs.
    localStorage.setItem(key, JSON.stringify(history.filter(n => n.persistent)
      .map(({ id, text, time, unread }) => ({ id, text, time, unread }))));
  } catch { /* The current session still has its history. */ }
  listeners.forEach(fn => fn());
}
export function notify(text: string, action?: Action, options: ToastOptions & {
  id?: string; persistent?: boolean; quiet?: boolean;
} = {}) {
  const id = options.id ?? uniqueId();
  const entry = { id, text, action, time: Date.now(), unread: true, persistent: options.persistent };
  save([entry, ...snapshot.history.filter(n => n.id !== id)].slice(0, 100));
  if (options.quiet) return;
  const shown = { title: options.title, detail: options.detail, progress: options.progress, sticky: options.sticky };
  toasts.forEach(fn => {
    const handle = fn(text, action, options.tone, shown);
    if (options.id && handle) live.set(options.id, handle);
  });
}

/**
 * Move a toast that is already on screen: a download bar, or a detail line that
 * changes while the card stays put. A no-op once the card is gone.
 */
export function updateToast(id: string, patch: ToastPatch) {
  const handle = live.get(id);
  if (!handle) return;
  if (!handle(patch)) live.delete(id);
}

// A torn-down stack leaves no card behind, so nothing should keep referencing one.
if (typeof window !== "undefined") {
  window.addEventListener("twilight-toasts-gone", () => live.clear());
}
export async function runAction(action: Action) {
  try { await action.run(); }
  catch (error) { notify(String(error), undefined, {tone: "error"}); }
}
export function activity(id: string, task?: Activity) {
  const tasks = new Map(snapshot.tasks);
  if (task) tasks.set(id, task);
  else if (!tasks.delete(id)) return;
  snapshot = { ...snapshot, tasks };
  listeners.forEach(fn => fn());
}
export function beginActivity(text: string) {
  const id = uniqueId();
  activity(id, { text });
  return () => activity(id);
}
