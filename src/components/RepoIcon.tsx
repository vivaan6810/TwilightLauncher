import type { CSSProperties } from "react";
import { Box } from "lucide-react";

export type RepoIconName =
  | "arrow-left-right" | "trash" | "more-vertical"
  | "archive" | "blocks" | "box" | "boxes" | "chart-column-big" | "compass" | "core-shaders"
  | "datapack" | "download" | "fabric" | "folder-open" | "forge" | "game" | "home" | "image"
  | "minecraft" | "modded" | "modloader" | "mrpack" | "neoforge" | "package"
  | "package-open" | "quilt" | "server" | "settings" | "terminal" | "user"
  | "save" | "vanilla" | "world";

export function RepoIcon({ name, className = "" }: { name: RepoIconName; className?: string }) {
  if (name === "box") return <Box aria-hidden="true" className={`shrink-0 ${className}`} />;
  const url = `/launcher-icons/${name}.svg`;
  const style: CSSProperties = {
    backgroundColor: "currentColor",
    maskImage: `url("${url}")`,
    maskPosition: "center",
    maskRepeat: "no-repeat",
    maskSize: "contain",
    WebkitMaskImage: `url("${url}")`,
    WebkitMaskPosition: "center",
    WebkitMaskRepeat: "no-repeat",
    WebkitMaskSize: "contain",
  };
  return <span aria-hidden="true" className={`inline-block shrink-0 ${className}`} style={style} />;
}
