// Default artwork: https://blockrender.dev/block/grass_block/
export function ProfileIcon({ icon }: { icon: string }) {
  const custom = icon.startsWith("data:image/");
  return (
    <span className="flex size-10 shrink-0 items-center justify-center overflow-hidden rounded-xl border border-border bg-elevated">
      <img
        src={custom ? icon : "/grass-block.png"}
        alt=""
        className={custom ? "size-full object-cover" : "size-8 object-contain [image-rendering:pixelated]"}
      />
    </span>
  );
}
