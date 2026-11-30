import type { CSSProperties } from "react";
import { type Camera, worldToScreen } from "../sim/camera";
import { smoothstep } from "../sim/math";
import type { LiquidBlob } from "../sim/types";
import {
  PROPOSAL_FONT_FAMILY,
  PROPOSAL_FONT_SIZE,
  PROPOSAL_FONT_WEIGHT,
  PROPOSAL_LINE_HEIGHT,
} from "./layout";

const labelFont = {
  fontFamily: PROPOSAL_FONT_FAMILY,
  fontSize: PROPOSAL_FONT_SIZE,
  fontWeight: PROPOSAL_FONT_WEIGHT,
  lineHeight: `${PROPOSAL_LINE_HEIGHT}px`,
} satisfies CSSProperties;

type Props = {
  blobs: LiquidBlob[];
  camera: Camera;
  worldPx: number;
  inspectId: string | null;
};

export function LabelsOverlay({ blobs, camera, worldPx, inspectId }: Props) {
  const occupied: { x: number; y: number; w: number; h: number }[] = [];
  // Keep the inspected or currently absorbing title readable in crowded areas.
  const priority = (blob: LiquidBlob) => {
    if (blob.phase.kind === "absorbing") return 2;
    return blob.id === inspectId ? 1 : 0;
  };
  const proposals = blobs
    .filter((blob) => blob.label && blob.phase.kind !== "consumed")
    .sort((a, b) => priority(b) - priority(a));

  return (
    <div className="liquid-labels" aria-hidden>
      <span
        className="liquid-player-label"
        style={{ transform: `translate(-50%, -50%) scale(${camera.zoom})` }}
      >
        <span className="liquid-player-mark" />
        You
      </span>
      {proposals.map((blob) => {
        const label = blob.label;
        if (!label) return null;

        const { x, y } = worldToScreen(camera, blob.position, worldPx);
        const phase = blob.phase;
        const progress =
          phase.kind === "absorbing" ? phase.elapsed / phase.duration : 0;
        const opacity = 1 - smoothstep(0.24, 0.98, progress);
        if (opacity <= 0) return null;

        const scale = camera.zoom * (1 - progress * 0.6);
        const w = (label.width * 0.5 + 5) * scale;
        const h = (label.height * 0.5 + 4) * scale;
        if (
          x + w < 0 ||
          x - w > camera.viewport.x ||
          y + h < 0 ||
          y - h > camera.viewport.y ||
          occupied.some(
            (other) =>
              Math.abs(other.x - x) < other.w + w &&
              Math.abs(other.y - y) < other.h + h,
          )
        ) {
          return null;
        }
        occupied.push({ x, y, w, h });

        return (
          <div
            key={blob.id}
            className="liquid-label"
            dir="auto"
            data-status={blob.status}
            data-selected={blob.id === inspectId || undefined}
            style={{
              ...labelFont,
              width: label.width + 2,
              opacity,
              transform: `translate(${x}px, ${y}px) translate(-50%, -50%) scale(${scale})`,
            }}
          >
            {label.lines.join("\n")}
          </div>
        );
      })}
    </div>
  );
}
