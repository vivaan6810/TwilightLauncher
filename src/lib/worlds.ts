/**
 * Restored snapshots are unpacked into `saves/` as "<world> (restored)", numbered
 * when repeated — see `snapshots::restore` in `crates/twilight-core` and the
 * browser mock in `lib/bridge.ts`. They are copies made by the backup screen, not the world the
 * player was actually in, so they are kept out of "Jump back in" while still
 * appearing in the library, where the player may want to open or delete them.
 */
export function isRestoredWorld(name: string): boolean {
  const marker = " (restored";
  const at = name.lastIndexOf(marker);
  if (at < 0) return false;
  // "(restored)", "(restored 2)" and the older "(restored <uuid>)" all end here;
  // a world the player named "My (restored) Castle" does not.
  return name.slice(at + marker.length).endsWith(")");
}
