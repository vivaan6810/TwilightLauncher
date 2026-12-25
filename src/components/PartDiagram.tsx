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
      {/* One unit is five pixels of the skin: the player is 8 px wide for the
          head and body, 4 px for each arm and leg, and 12 px tall for the body.
          Laid out on that grid it reads as a player instead of a stack of boxes. */}
      <div className="mx-auto grid w-20 grid-cols-4 grid-rows-[2.5rem_3.75rem_3.75rem] gap-[2px]">
        {block("head", "col-start-2 col-span-2")}
        {block("rightArm", "col-start-1 row-start-2")}
        {block("body", "col-start-2 col-span-2 row-start-2")}
        {block("leftArm", "col-start-4 row-start-2")}
        {block("rightLeg", "col-start-2 row-start-3")}
        {block("leftLeg", "col-start-3 row-start-3")}
      </div>
      {hidden.length > 0 && (
        <div className="mt-1 flex justify-end text-[10px] text-muted">
          <button type="button" onClick={onShowAll}
            className="rounded border border-border px-1.5 py-0.5 hover:bg-elevated">Reset</button>
        </div>
      )}
    </div>
  );
};
