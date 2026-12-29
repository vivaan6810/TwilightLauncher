import { LauncherBridge as Bridge } from "./bridge";
import {
  announcementDelay,
  announcementKey,
  announcementUrl,
  ANNOUNCEMENT_INITIAL_DELAY_MS,
  displayableAnnouncement,
  isAnnouncementExpired,
} from "./announcements";
import type { Announcement, LauncherSettings } from "../types/launcher";

export type AnnouncementPresentation = "banner" | "dialog";

export interface AnnouncementView {
  current: Announcement | null;
  presentation: AnnouncementPresentation | null;
  /** True once the current announcement was persisted as seen (e.g. by
      opening its banner) while its dialog is still being read. */
  completed: boolean;
}

interface AnnouncementState {
  settings: LauncherSettings | null;
  current: Announcement | null;
  queued: Announcement | null;
  presentation: AnnouncementPresentation | null;
  completed: boolean;
  /** Keys finished in this session, including ones whose persistence failed. */
  sessionSeen: Set<string>;
  failures: number;
  checking: boolean;
  timer: ReturnType<typeof setTimeout> | null;
  disposed: boolean;
  /** Bumped when polling is cancelled (opt-out/dispose) so a check that is
      already in flight cannot present its result afterwards. */
  generation: number;
}

const state: AnnouncementState = {
  settings: null,
  current: null,
  queued: null,
  presentation: null,
  completed: false,
  sessionSeen: new Set(),
  failures: 0,
  checking: false,
  timer: null,
  disposed: false,
  generation: 0,
};

let snapshot: AnnouncementView = { current: null, presentation: null, completed: false };
const listeners = new Set<() => void>();

function emit() {
  snapshot = { current: state.current, presentation: state.presentation, completed: state.completed };
  for (const listener of [...listeners]) listener();
}

function enabled(): boolean {
  return state.settings?.announcements_enabled !== false;
}

/** App marks the root element while the idle-while-playing screen is up. */
function busy(): boolean {
  return document.documentElement.hasAttribute("data-game-mode");
}

export function subscribeAnnouncements(listener: () => void): () => void {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}

export function getAnnouncementSnapshot(): AnnouncementView {
  return snapshot;
}

function schedule(ms: number) {
  if (state.disposed) return;
  if (state.timer) clearTimeout(state.timer);
  state.timer = setTimeout(() => { void runCheck(); }, ms);
}

function scheduleNext() {
  if (state.disposed || !enabled()) return;
  schedule(announcementDelay(state.failures));
}

async function runCheck(): Promise<void> {
  if (state.disposed || state.checking || !enabled()) return;
  const generation = state.generation;
  state.checking = true;
  try {
    const announcement = displayableAnnouncement(
      await Bridge.latestAnnouncement(),
      [...(state.settings?.seen_announcements ?? []), ...state.sessionSeen],
    );
    state.failures = 0;
    // The user may have opted out (or the UI unmounted) while the request
    // was in flight; a stale result must never be presented.
    if (!state.disposed && generation === state.generation && enabled()) {
      present(announcement);
    }
  } catch {
    // Network/server failure: no announcement this check. Back off and let
    // the next scheduled check retry; launching is never affected.
    state.failures += 1;
  } finally {
    state.checking = false;
    scheduleNext();
  }
}

/**
 * Show an announcement once, one at a time. While a game is running the
 * presentation is a quiet banner (the root-level component renders it, so
 * it survives the idle-while-playing screen); otherwise a dialog. A newer
 * displayable announcement waits behind the current one — the backend
 * serves a single "latest", so at most one waits in the queue.
 */
function present(announcement: Announcement | null) {
  if (!announcement || !enabled()) return;
  const key = announcementKey(announcement);
  if (state.sessionSeen.has(key)) return;
  if (state.current) {
    const queuedKey = state.queued ? announcementKey(state.queued) : null;
    if (key !== announcementKey(state.current) && key !== queuedKey) {
      state.queued = announcement;
    }
    return;
  }
  state.current = announcement;
  state.completed = false;
  state.presentation = busy() ? "banner" : "dialog";
  emit();
}

function promoteQueued() {
  const next = state.queued;
  state.queued = null;
  state.current = null;
  state.completed = false;
  state.presentation = null;
  if (next && !state.sessionSeen.has(announcementKey(next)) && !isAnnouncementExpired(next)) {
    state.current = next;
    state.presentation = busy() ? "banner" : "dialog";
  }
  emit();
}

async function persistSeen(announcement: Announcement) {
  try {
    const settings = await Bridge.markAnnouncementSeen(announcement);
    if (state.settings && settings.seen_announcements) {
      state.settings = { ...state.settings, seen_announcements: settings.seen_announcements };
      window.dispatchEvent(new CustomEvent("twilight:announcements-seen", { detail: settings }));
    }
  } catch {
    // The in-session seen set still prevents a repeat this run; if the
    // write genuinely failed the backend serves it again next launch.
  }
}

/** Finish whatever is current: record it seen (once) and promote the queue. */
function finishCurrent(expectedKey?: string) {
  const finished = state.current;
  if (!finished) return;
  const key = announcementKey(finished);
  if (expectedKey !== undefined && expectedKey !== key) return;
  const needsPersist = !state.completed;
  state.sessionSeen.add(key);
  promoteQueued();
  if (needsPersist) void persistSeen(finished);
}

/** Banner/dialog dismiss or "Got it": completes the one-time flow. */
export function dismissCurrentAnnouncement(expectedKey?: string) {
  finishCurrent(expectedKey);
}

/**
 * Banner "Read": opening the full announcement completes the one-time flow
 * (it is persisted as seen now), but the dialog stays up to be read; its
 * dismiss then only promotes whatever waited behind it.
 */
export function openCurrentAnnouncement() {
  const current = state.current;
  if (!current || state.presentation !== "banner") return;
  state.presentation = "dialog";
  emit();
  if (!state.completed) {
    state.completed = true;
    state.sessionSeen.add(announcementKey(current));
    void persistSeen(current);
  }
}

/** Dialog action button: mark seen on click, close, then open the link. */
export async function openAnnouncementUrl(announcement: Announcement) {
  if (!state.current || announcementKey(state.current) !== announcementKey(announcement)) return;
  const url = announcementUrl(announcement);
  finishCurrent(announcementKey(announcement));
  try {
    if (url) await Bridge.openProjectLink(url);
  } catch {
    // The backend restricted this to HTTPS; if opening fails the
    // announcement is still completed so it is not nagged about again.
  }
}

/**
 * Re-decide banner vs dialog after the game state changes (a dialog open
 * when a game starts becomes a banner; a banner left over when the game
 * exits becomes a dialog). Called by the prompt component's observer.
 */
export function syncAnnouncementPresentation() {
  if (!state.current || !state.presentation) return;
  const desired: AnnouncementPresentation = busy() ? "banner" : "dialog";
  if (desired === state.presentation) return;
  // An announcement the user explicitly opened from its banner stays a
  // dialog while they read it; demoting it back to a banner mid-read
  // would detach the dialog under them.
  if (desired === "banner" && state.completed) return;
  state.presentation = desired;
  emit();
}

/**
 * Stop presenting without marking anything seen: used for opt-out, so
 * re-enabling later can still show the latest unseen announcement.
 */
export function dismissAllAnnouncements() {
  state.generation += 1;
  state.current = null;
  state.queued = null;
  state.presentation = null;
  state.completed = false;
  emit();
}

/**
 * Wire the announcement center to the launcher's settings. Called once with
 * the startup settings and again whenever settings change in the UI.
 * Turning the setting off stops polling, dismisses any pending dialog, and
 * makes no further requests; turning it back on resumes checking at once.
 * A later call after dispose() (React StrictMode remount) restarts cleanly.
 */
export function initAnnouncements(settings: LauncherSettings) {
  const wasEnabled = !state.disposed && state.settings !== null && enabled();
  state.settings = settings;
  state.disposed = false;
  if (!enabled()) {
    if (state.timer) { clearTimeout(state.timer); state.timer = null; }
    dismissAllAnnouncements();
    return;
  }
  if (!wasEnabled) {
    state.failures = 0;
    schedule(ANNOUNCEMENT_INITIAL_DELAY_MS);
  }
}

export function disposeAnnouncements() {
  state.disposed = true;
  state.generation += 1;
  if (state.timer) { clearTimeout(state.timer); state.timer = null; }
}
