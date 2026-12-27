export type ModInfo = {
  file: string;
  ids: string[];
  versions: string[];
  provides: string[];
  requires: string[];
};
export type ModReport = { mods: ModInfo[]; fingerprint: string };
export type Trial = { fingerprint: string; exclude: string[] };
export type Answer = { exclude: string[]; reproduced: boolean };

export function duplicates(mods: ModInfo[]) {
  const groups = new Map<string, ModInfo[]>();
  for (const mod of mods) {
    for (const id of new Set(mod.ids)) {
      const copies = groups.get(id) ?? [];
      copies.push(mod);
      groups.set(id, copies);
    }
  }
  return [...groups].filter(([, copies]) => copies.length > 1);
}

// Minimize a reproducible failure. A passing subset alone doesn't prove
// the other half is faulty, since a pair of mods may only fail together.
export function nextTrial(mods: ModInfo[], answers: Answer[]) {
  const providers = new Map<string, ModInfo[]>();
  for (const mod of mods) {
    for (const id of [...mod.ids, ...mod.provides]) {
      const group = providers.get(id) ?? [];
      group.push(mod);
      providers.set(id, group);
    }
  }
  const last = [...answers].reverse().find(a => a.reproduced);
  const removed = new Set(last?.exclude);
  const suspects = mods.filter(m => !removed.has(m.file));
  const tried = new Set(answers.map(a => JSON.stringify(a.exclude)));
  // Start with an empty baseline, then try progressively smaller removals.
  for (let width = suspects.length; width; width = width === 1 ? 0 : Math.ceil(width / 2)) {
    for (let i = 0; i < suspects.length; i += width) {
      const keep = new Set(suspects.filter((_, j) => j < i || j >= i + width));
      for (const mod of keep) {
        for (const id of mod.requires) {
          for (const dep of providers.get(id) ?? []) keep.add(dep);
        }
      }
      if (keep.size >= suspects.length) continue;
      const exclude = mods.filter(m => !keep.has(m)).map(m => m.file);
      if (!tried.has(JSON.stringify(exclude))) return { suspects, exclude };
    }
  }
  return { suspects, exclude: null };
}
