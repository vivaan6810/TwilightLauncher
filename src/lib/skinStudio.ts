/**
 * Local studio state: drafts and colour palettes.
 *
 * Both are the player's own scratch space, so they live in `localStorage`
 * rather than the launcher state file — losing them with a cleared cache is
 * acceptable, losing the wardrobe is not.
 */
import type { EditorKind } from "./skinParts";

export interface Draft {
  id: string;
  kind: EditorKind;
  name?: string;
  width: number;
  height: number;
  dataUrl: string;
  overlay?: string;
  variant?: "slim" | "classic";
  at: number;
}

export interface SavedPalette {
  name: string;
  colours: string[];
}

const DRAFTS_KEY = "twilight.skinDrafts.v1";
const PALETTES_KEY = "twilight.skinPalettes.v1";
const TIPS_KEY = "twilight.skinTipsSeen.v1";
const MAX_DRAFTS = 8;

function read<T>(key: string, fallback: T): T {
  try {
    const raw = localStorage.getItem(key);
    if (!raw) return fallback;
    return JSON.parse(raw) as T;
  } catch {
    return fallback;
  }
}

function write(key: string, value: unknown) {
  try {
    localStorage.setItem(key, JSON.stringify(value));
    return true;
  } catch {
    return false;
  }
}

export function loadDrafts(): Draft[] {
  const drafts = read<Draft[]>(DRAFTS_KEY, []);
  return Array.isArray(drafts) ? drafts.filter((d) => typeof d?.dataUrl === "string") : [];
}

export function saveDraft(draft: Omit<Draft, "id" | "at">): Draft[] | null {
  const next: Draft[] = [
    { ...draft, id: Math.random().toString(36).slice(2), at: Date.now() },
    ...loadDrafts(),
  ].slice(0, MAX_DRAFTS);
  return write(DRAFTS_KEY, next) ? next : null;
}

export function removeDraft(id: string): Draft[] {
  const next = loadDrafts().filter((draft) => draft.id !== id);
  return write(DRAFTS_KEY, next) ? next : loadDrafts();
}

export function loadPalettes(): SavedPalette[] {
  const palettes = read<SavedPalette[]>(PALETTES_KEY, []);
  return Array.isArray(palettes)
    ? palettes.filter((p) => typeof p?.name === "string" && Array.isArray(p.colours))
    : [];
}

export function savePalette(name: string, colours: string[]): SavedPalette[] | null {
  const clean = name.trim().slice(0, 32) || "Palette";
  const rest = loadPalettes().filter((palette) => palette.name !== clean);
  const next = [{ name: clean, colours: colours.slice(0, 256) }, ...rest].slice(0, 12);
  return write(PALETTES_KEY, next) ? next : null;
}

export function removePalette(name: string): SavedPalette[] {
  const next = loadPalettes().filter((palette) => palette.name !== name);
  return write(PALETTES_KEY, next) ? next : loadPalettes();
}

export function tipsSeen(): boolean {
  return read<boolean>(TIPS_KEY, false) === true;
}

export function markTipsSeen() {
  write(TIPS_KEY, true);
}
