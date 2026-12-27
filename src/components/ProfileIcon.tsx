import { Globe, Mountain, Pickaxe } from "lucide-react";

export const profileIconOptions = [
  ["backpack", "Backpack"],
  ["beacon", "Beacon"],
  ["blue-shark", "Blue shark"],
  ["bookshelf", "Bookshelf"],
  ["brown-bear", "Brown bear"],
  ["cake", "Cake"],
  ["campfire", "Campfire"],
  ["chest", "Chest"],
  ["cogwheel", "Cogwheel"],
  ["command-block", "Command block"],
  ["cooking-pot", "Cooking pot"],
  ["couch", "Couch"],
  ["crafting-table", "Crafting table"],
  ["creeper", "Creeper"],
  ["enchanting-table", "Enchanting table"],
  ["ender-chest", "Ender chest"],
  ["ender-dragon", "Ender dragon"],
  ["engine", "Engine"],
  ["fabric", "Fabric"],
  ["forge", "Forge"],
  ["globe", "Globe"],
  ["image-2", "Additional icon 1"],
  ["image-3", "Additional icon 2"],
  ["image-4", "Additional icon 3"],
  ["image-5", "Additional icon 4"],
  ["image-6", "Additional icon 5"],
  ["image-7", "Additional icon 6"],
  ["image-8", "Additional icon 7"],
  ["image-9", "Additional icon 8"],
  ["image-10", "Additional icon 9"],
  ["image-11", "Additional icon 10"],
  ["image-12", "Additional icon 11"],
  ["image-13", "Additional icon 12"],
  ["image-14", "Additional icon 13"],
  ["image-15", "Additional icon 14"],
  ["image-16", "Additional icon 15"],
  ["image-17", "Additional icon 16"],
  ["image-18", "Additional icon 17"],
  ["image-19", "Additional icon 18"],
  ["image-20", "Additional icon 19"],
  ["image-21", "Additional icon 20"],
  ["mr-pack", "Mr. Pack"],
  ["mountain", "Mountain"],
  ["pickaxe", "Pickaxe"],
  ["quilt", "Quilt"],
  ["redstone-block", "Redstone block"],
  ["sculk-sensor", "Sculk sensor"],
  ["space-helmet", "Space helmet"],
  ["sticky-piston", "Sticky piston"],
  ["terminal", "Terminal"],
  ["tiny-potato", "Tiny potato"],
  ["zombie", "Zombie"],
] as const;

const legacyProfileIcons = { globe: Globe, mountain: Mountain, pickaxe: Pickaxe };

// Default artwork: https://blockrender.dev/block/grass_block/
export function ProfileIcon({ icon }: { icon: string }) {
  const custom = icon.startsWith("data:image/");
  const builtin = profileIconOptions.some(([id]) => id === icon);
  const LegacySymbol = legacyProfileIcons[icon as keyof typeof legacyProfileIcons];
  return (
    <span className="flex size-10 shrink-0 items-center justify-center overflow-hidden rounded-xl border border-border bg-elevated">
      {LegacySymbol ? <LegacySymbol size={23} aria-hidden="true" /> : <img
        src={custom ? icon : builtin ? `/profile-icons/${icon}.webp` : "/grass-block.png"}
        alt=""
        loading={custom ? "eager" : "lazy"}
        decoding="async"
        className={custom ? "size-full object-cover" : "size-full object-contain"}
      />}
    </span>
  );
}
