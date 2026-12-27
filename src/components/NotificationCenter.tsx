import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { createPortal } from "react-dom";
import { Bell, X } from "lucide-react";
import { notifications, runAction, type Action } from "../lib/notifications";

export function ProgressBar({ percent, label }: { percent?: number; label: string }) {
  return <div role="progressbar" aria-label={label} aria-valuenow={percent}
    className="h-1.5 overflow-hidden rounded-full bg-fg/10">
    <div className={percent === undefined ? "h-full bg-accent/50 motion-safe:animate-pulse" :
      "h-full origin-left rounded-full bg-accent motion-safe:transition-transform"}
      style={{ transform: percent === undefined ? undefined : "scaleX(" + Math.max(0, Math.min(100, percent)) / 100 + ")" }}/>
  </div>;
}

export function NotificationCenter() {
  const { history, tasks } = useSyncExternalStore(notifications.subscribe, notifications.read);
  const [open, setOpen] = useState(false);
  const panel = useRef<HTMLElement>(null);
  const bell = useRef<HTMLButtonElement>(null);
  const unread = history.filter(n => n.unread).length;
  const update = tasks.get("update");
  useEffect(() => { if (open && unread) notifications.markRead(); }, [open, unread]);
  useEffect(() => {
    if (!open) return;
    function outside(e: PointerEvent) {
      if (!panel.current?.contains(e.target as Node) && !bell.current?.contains(e.target as Node)) setOpen(false);
    }
    function escape(e: KeyboardEvent) {
      if (e.key === "Escape") { setOpen(false); bell.current?.focus(); }
    }
    document.addEventListener("pointerdown", outside);
    document.addEventListener("keydown", escape);
    return () => {
      document.removeEventListener("pointerdown", outside);
      document.removeEventListener("keydown", escape);
    };
  }, [open]);
  const act = (action: Action) => { setOpen(false); void runAction(action); };
  const actionButton = (action?: Action) => action &&
    <button className="mt-2 rounded-lg bg-fg/10 px-3 py-1.5 font-medium hover:bg-fg/20" onClick={() => act(action)}>{action.label}</button>;
  return <>
    {update?.action && <button className="rounded-lg bg-accent px-2 py-1 text-xs text-accent-fg tabular-nums"
      onClick={() => act(update.action!)}>Update {update.percent === undefined ? "…" : update.percent + "%"}</button>}
    <button ref={bell} aria-label="Notifications" aria-expanded={open} onClick={() => setOpen(v => !v)}
      className="flex items-center gap-1 rounded-lg px-2 py-1 text-muted hover:bg-elevated">
      <Bell size={15}/>{!!tasks.size && <span className="size-2 rounded-full bg-accent"/>}{!!unread && <small>{unread}</small>}
    </button>
    {open && createPortal(<section ref={panel} onMouseDown={e => e.stopPropagation()} aria-label="Notification history"
      className="fixed right-3 top-12 z-[120] max-h-[75vh] w-96 max-w-[95vw] overflow-auto rounded-2xl border border-border bg-surface p-4 text-xs text-fg shadow-2xl">
      <div className="flex items-center gap-3"><strong className="mr-auto text-base">Notifications</strong>
        {!!history.length && <button className="text-muted hover:text-fg" onClick={() => notifications.dismiss()}>Clear all</button>}
        <button aria-label="Close notifications" onClick={() => setOpen(false)}><X size={16}/></button></div>
      {[...tasks].map(([id, t]) => <div key={id} className="mt-3 rounded-xl bg-elevated p-3 break-words">
        <strong>{t.text}</strong><div className="my-2"><ProgressBar percent={t.percent} label={t.text}/></div>
        {t.detail && <div className="text-muted tabular-nums">{t.detail}</div>}{actionButton(t.action)}
      </div>)}
      {history.map(n => <div key={n.id} className="mt-3 border-t border-border pt-3 break-words">
        <div className="mb-1 flex justify-between text-muted"><time>{new Date(n.time).toLocaleString()}</time>
          <button aria-label="Remove notification" onClick={() => notifications.dismiss(n.id)}><X size={14}/></button></div>
        <div>{n.text}</div>{actionButton(n.action)}
      </div>)}
      {!tasks.size && !history.length && <p className="mt-4 text-muted">No notifications yet.</p>}
    </section>, document.body)}
  </>;
}
