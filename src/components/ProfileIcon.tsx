import { Backpack, Box, Flame, Globe, Mountain, Pickaxe } from "lucide-react";

export const profileIconOptions = [
  ["cube", "Grass block", null],
  ["backpack", "Backpack", Backpack],
  ["chest", "Chest", Box],
  ["campfire", "Campfire", Flame],
  ["globe", "Globe", Globe],
  ["mountain", "Mountain", Mountain],
  ["pickaxe", "Pickaxe", Pickaxe],
] as const;

// Default artwork: https://blockrender.dev/block/grass_block/
export function ProfileIcon({ icon }: { icon: string }) {
  const custom = icon.startsWith("data:image/");
  const Symbol = profileIconOptions.find(([id]) => id === icon)?.[2];
  return (
    <span className="flex size-10 shrink-0 items-center justify-center overflow-hidden rounded-xl border border-border bg-elevated">
      {Symbol ? <Symbol size={23} aria-hidden="true" /> : <img
        src={custom ? icon : "/grass-block.png"}
        alt=""
        className={custom ? "size-full object-cover" : "size-8 object-contain [image-rendering:pixelated]"}
      />}
    </span>
  );
}
