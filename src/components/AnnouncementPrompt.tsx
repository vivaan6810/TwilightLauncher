import { useEffect, useRef, useSyncExternalStore } from "react";
import { AlertTriangle, ExternalLink, Megaphone, X } from "lucide-react";
import { announcementKey, announcementUrl } from "../lib/announcements";
import {
  dismissCurrentAnnouncement,
  getAnnouncementSnapshot,
  openAnnouncementUrl,
  openCurrentAnnouncement,
  subscribeAnnouncements,
  syncAnnouncementPresentation,
} from "../lib/announcementCenter";

/**
 * One-time launcher announcements, mounted at the root (next to
 * UpdatePrompt) so it survives the idle-while-playing screen: while a game
 * runs, the announcement is a quiet banner in the corner instead of a
 * modal; when the game state flips, the center re-decides the presentation.
 */
export function AnnouncementPrompt() {
  const { current, presentation } = useSyncExternalStore(
    subscribeAnnouncements,
    getAnnouncementSnapshot,
    getAnnouncementSnapshot,
  );
  const dialog = useRef<HTMLDialogElement>(null);

  useEffect(() => {
    const element = dialog.current;
    if (!element || presentation !== "dialog" || !current) return;
    if (!element.open) element.showModal();
    element.querySelector<HTMLElement>("[data-announcement-dismiss]")?.focus({ preventScroll: true });
  }, [current, presentation]);

  useEffect(() => {
    const observer = new MutationObserver(syncAnnouncementPresentation);
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ["data-game-mode"] });
    syncAnnouncementPresentation();
    return () => observer.disconnect();
  }, []);

  if (!current || !presentation) return null;
  const key = announcementKey(current);
  const url = announcementUrl(current);
  const critical = current.level === "critical";

  if (presentation === "banner") {
    return (
      <div className="fixed bottom-4 right-4 z-[130] w-[min(20rem,calc(100vw-2rem))]" role="region" aria-label="Announcement">
        <div className="launcher-toast" data-tone={critical ? "error" : current.level === "warning" ? "warning" : "info"}>
          <span className="toast-icon" aria-hidden="true">
            {critical || current.level === "warning" ? <AlertTriangle /> : <Megaphone />}
          </span>
          <span className="toast-body">
            <strong className="toast-title">{current.title}</strong>
            {current.body && <span className="toast-detail line-clamp-3 whitespace-pre-wrap">{current.body}</span>}
          </span>
          <span className="toast-actions">
            <button type="button" className="toast-action" onClick={openCurrentAnnouncement}>Read</button>
            <button type="button" className="toast-close" style={{ opacity: 1, pointerEvents: "auto" }}
              aria-label="Dismiss announcement" onClick={() => dismissCurrentAnnouncement(key)}>
              <X />
            </button>
          </span>
        </div>
      </div>
    );
  }

  return (
    <dialog
      ref={dialog}
      aria-labelledby="announcement-title"
      onCancel={event => { event.preventDefault(); dismissCurrentAnnouncement(key); }}
      className="m-auto max-h-[85vh] w-[min(30rem,92vw)] overflow-auto rounded-2xl border border-border bg-surface p-6 text-fg shadow-2xl backdrop:bg-black/70 backdrop:backdrop-blur-sm"
    >
      <button type="button" aria-label="Dismiss" onClick={() => dismissCurrentAnnouncement(key)}
        className="absolute right-3 top-3 rounded-lg p-2">
        <X size={16} />
      </button>
      <p className="flex items-center gap-1.5 pr-8 text-xs text-muted">
        {critical || current.level === "warning" ? <AlertTriangle size={14} /> : <Megaphone size={14} />}
        Announcement{critical ? " — important" : ""}
      </p>
      <h2 id="announcement-title" className="my-2 text-lg font-semibold">{current.title}</h2>
      {current.body && (
        <p className="max-h-64 overflow-auto whitespace-pre-wrap break-words text-sm text-muted">{current.body}</p>
      )}
      <div className="mt-4 flex flex-wrap gap-2">
        {url && (
          <button type="button" onClick={() => void openAnnouncementUrl(current)}
            className="inline-flex items-center gap-2 rounded-lg bg-accent px-4 py-2 text-sm font-semibold text-accent-fg">
            <ExternalLink size={16} /> Learn more
          </button>
        )}
        <button type="button" data-announcement-dismiss onClick={() => dismissCurrentAnnouncement(key)}
          className="inline-flex items-center gap-2 rounded-lg bg-elevated px-4 py-2 text-sm font-semibold hover:bg-surface">
          Got it
        </button>
      </div>
    </dialog>
  );
}
