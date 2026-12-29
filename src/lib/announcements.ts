import type { Announcement } from "../types/launcher";

/** First check shortly after the main UI loads; then a jittered ~5 minutes. */
export const ANNOUNCEMENT_INITIAL_DELAY_MS = 750;
export const ANNOUNCEMENT_POLL_MS = 5 * 60_000;
/** Failure backoff: 1m -> 2m -> 5m cap, reset by any successful check. */
export const ANNOUNCEMENT_BACKOFF_MS = [60_000, 120_000, 300_000] as const;

export function announcementDelay(failures: number, random: () => number = Math.random): number {
  const base = failures <= 0
    ? ANNOUNCEMENT_POLL_MS
    : ANNOUNCEMENT_BACKOFF_MS[Math.min(failures - 1, ANNOUNCEMENT_BACKOFF_MS.length - 1)];
  return base + Math.floor(random() * 30_000);
}

/** Must match `announcements::announcement_key` in twilight-core. */
export function announcementKey(announcement: Pick<Announcement, "id" | "updated_at" | "created_at">): string {
  const version = (announcement.updated_at || "").trim() || (announcement.created_at || "").trim();
  return `${announcement.id.trim()}\u001f${version}`;
}

export function isAnnouncementExpired(announcement: Announcement, now: number = Date.now()): boolean {
  if (!announcement.expires_at) return false;
  const time = Date.parse(announcement.expires_at);
  return Number.isNaN(time) || time <= now;
}

/** The frontend mirror of the backend displayability rule. */
export function displayableAnnouncement(
  announcement: Announcement | null | undefined,
  seen: readonly string[] = [],
  now: number = Date.now(),
): Announcement | null {
  if (!announcement) return null;
  if (!announcement.id?.trim() || !announcement.title?.trim()) return null;
  if (isAnnouncementExpired(announcement, now)) return null;
  return seen.includes(announcementKey(announcement)) ? null : announcement;
}

export function announcementUrl(announcement: Announcement): string | null {
  if (!announcement.url) return null;
  try {
    const url = new URL(announcement.url);
    return url.protocol === "https:" && !url.username && !url.password ? announcement.url : null;
  } catch {
    return null;
  }
}
