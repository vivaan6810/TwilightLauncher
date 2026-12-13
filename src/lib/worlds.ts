/**
 * Restored snapshots are unpacked into `saves/` as "<world> (restored)", numbered
 * when repeated — see `snapshots::restore` in `crates/twilight-core` and the
 * browser mock in `lib/bridge.ts`. Kept in step with `snapshots::is_restored`. They are copies made by the backup screen, not the world the
 * player was actually in, so they are kept out of "Jump back in" while still
 * appearing in the library, where the player may want to open or delete them.
 */
export function isRestoredWorld(name: string): boolean {
  const marker = " (restored";
  const at = name.lastIndexOf(marker);
  if (at < 0) return false;
  const tail = name.slice(at + marker.length);
  if (tail === ")") return true;
  // Only a plain number or the legacy 32-digit uuid were ever generated, so a
  // world the player named "Base (restored) (final)" keeps its place.
  if (!tail.startsWith(" ") || !tail.endsWith(")")) return false;
  const id = tail.slice(1, -1);
  return /^\d+$/.test(id) || /^[0-9a-f]{32}$/i.test(id);
}
