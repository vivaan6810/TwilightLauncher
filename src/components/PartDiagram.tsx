import React from "react";
import { PART_LABELS, type PartId } from "../lib/skinParts";

/**
 * A small player seen from the front. Each block is one part, and clicking it
 * hides that part on the model the same way the outer-layer switch works.
 * Handy for painting a cape on the back without the arms in the way.
 */
export const PartDiagram: React.FC<{
  hidden: string[];
  onToggle: (id: PartId) => void;
  onShowAll: () => void;
}> = ({ hidden, onToggle, onShowAll }) => {
  const block = (id: "head" | "body" | "rightArm" | "leftArm" | "rightLeg" | "leftLeg", className: string) => {
    const off = hidden.includes(id);
    return (
      <button
        key={id}
        type="button"
        onClick={() => onToggle(id)}
        title={`${PART_LABELS[id]} — click to ${off ? "show" : "hide"}`}
        aria-pressed={!off}
        className={`rounded-[3px] border border-border transition-opacity ${off ? "opacity-25" : "bg-fg/80"} ${className}`}
      />
    );
  };

  return (
    <div className="mb-2">
      <div className="mx-auto grid w-[104px] grid-cols-4 gap-[3px]">
        {block("head", "col-start-2 col-span-2 h-9")}
        {block("rightArm", "col-start-1 row-start-2 h-full")}
        {block("body", "col-start-2 col-span-2 row-start-2 h-10")}
        {block("leftArm", "col-start-4 row-start-2 h-full")}
        {block("rightLeg", "col-start-2 row-start-3 h-10")}
        {block("leftLeg", "col-start-3 row-start-3 h-10")}
      </div>
      <div className="mt-1 flex items-center justify-between text-[10px] text-muted">
        <span>{hidden.length ? `${hidden.length} hidden` : "All parts shown"}</span>
        <button type="button" onClick={onShowAll} disabled={!hidden.length}
          className="rounded border border-border px-1.5 py-0.5 disabled:opacity-40">Reset</button>
      </div>
    </div>
  );
};
