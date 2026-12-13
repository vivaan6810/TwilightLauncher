import { useLayoutEffect, useRef, useState } from "react";
import history from "../release-history.json";
import manifest from "../../package.json";

const releases = Object.entries(history);
const sections = [
  { key: "added", label: "Added", empty: "No additions recorded." },
  { key: "changed", label: "Changed", empty: "" },
  { key: "removed", label: "Removed", empty: "No removals recorded." },
] as const;

export function Changelog({ onClose }: { onClose: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [selected, setSelected] = useState(releases.find(([version]) => version === manifest.version)?.[0] ?? releases[0][0]);
  const notes = releases.find(([version]) => version === selected)?.[1] ?? releases[0]?.[1] ?? {};

  useLayoutEffect(() => {
    const element = dialog.current;
    if (!element) return;
    const previous = document.activeElement;
    element.showModal();
    return () => {
      element.close();
      if (previous instanceof HTMLElement) previous.focus();
    };
  }, []);

  return <dialog ref={dialog} aria-labelledby="changelog-title" onCancel={event => {
    event.preventDefault();
    onClose();
  }} className="fixed inset-0 m-auto max-h-[85vh] w-[min(92vw,36rem)] overflow-auto rounded-2xl border border-border bg-surface p-0 text-fg shadow-2xl backdrop:bg-black/75">
    <div className="sticky top-0 flex flex-wrap items-center justify-between gap-3 border-b border-border bg-surface p-5">
      <h1 id="changelog-title" className="launcher-heading text-2xl">Changelog</h1>
      <div className="flex items-center gap-2 text-sm">
        <select aria-label="Release version" value={selected} onChange={event => setSelected(event.target.value)}
          className="rounded-lg border border-border bg-elevated px-3 py-2">
          {releases.map(([version]) => <option value={version} key={version}>
            v{version}{version === manifest.version ? " · Current" : ""}
          </option>)}
        </select>
        <button type="button" onClick={onClose} className="rounded-lg bg-elevated px-3 py-2">Close</button>
      </div>
    </div>
    <div className="space-y-5 p-5" aria-live="polite">
      {sections.map(({ key, label, empty }) => {
        // A release note may omit a section; one missing key used to blank the dialog.
        const items = notes[key] ?? [];
        return items.length || empty ? <section key={key}>
          <h2 className="mb-2 text-sm font-semibold">{label}</h2>
          {items.length ? <ul className="list-disc space-y-2 pl-5 text-sm text-muted">
            {items.map(note => <li key={note}>{note}</li>)}
          </ul> : <p className="text-sm text-muted">{empty}</p>}
        </section> : null;
      })}
    </div>
  </dialog>;
}
