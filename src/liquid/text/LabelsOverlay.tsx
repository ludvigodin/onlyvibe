import { useMemo } from "react";
import type { Camera } from "../sim/camera";
import { worldToScreen } from "../sim/camera";
import type { LiquidBlob } from "../sim/types";
import { wrapLabelLines } from "./layout";

type Props = {
  blobs: LiquidBlob[];
  camera: Camera;
  worldPx: number;
  playerPos: { x: number; y: number };
  inspectId: string | null;
  interactionRadius: number;
};

export function LabelsOverlay({
  blobs,
  camera,
  worldPx,
  playerPos,
  inspectId,
  interactionRadius,
}: Props) {
  const items = useMemo(() => {
    return blobs
      .filter((b) => b.kind === "proposal" && b.phase.kind !== "consumed")
      .map((b) => {
        const screen = worldToScreen(camera, b.position, worldPx);
        const dist = Math.hypot(
          b.position.x - playerPos.x,
          b.position.y - playerPos.y,
        );
        const opacity =
          Math.min(1, Math.max(0, 1 - (dist - 16) / 4)) * b.materialTint[3];
        const close = dist < Math.min(5.5, interactionRadius * 3);
        const inspecting = inspectId === b.id;
        const absorbing =
          b.phase.kind === "absorbing" ? Math.min(1, b.phase.elapsed / 1.1) : 0;
        return { b, screen, opacity, close, inspecting, absorbing, dist };
      })
      .filter((i) => i.opacity > 0.04);
  }, [blobs, camera, worldPx, playerPos, inspectId, interactionRadius]);

  return (
    <div className="liquid-labels" aria-hidden>
      {items.map(({ b, screen, opacity, close, inspecting, absorbing }) => {
        const title = wrapLabelLines(b.title);
        const showSub = close || inspecting || absorbing > 0.05;
        // Slide toward center during absorption
        const cx = camera.viewport.x * 0.5;
        const cy = camera.viewport.y * 0.5;
        const lx = screen.x + (cx - screen.x) * absorbing * 0.85;
        const ly = screen.y + (cy - screen.y) * absorbing * 0.85;
        const labelOpacity = opacity * (1 - absorbing * 0.85);
        return (
          <div
            key={b.id}
            className={`liquid-label${b.status === "failed" ? " is-failed" : ""}`}
            style={{
              left: lx,
              top: ly,
              opacity: labelOpacity,
              transform: `translate(-50%, -50%) scale(${1 - absorbing * 0.25})`,
            }}
          >
            <div className="liquid-label-title">{title}</div>
            {showSub && b.subtitle ? (
              <div className="liquid-label-sub">
                {wrapLabelLines(b.subtitle, 2)}
              </div>
            ) : null}
            {inspecting && b.detail ? (
              <div className="liquid-label-detail">
                {wrapLabelLines(b.detail, 3)}
              </div>
            ) : null}
          </div>
        );
      })}
    </div>
  );
}
