import { useEffect, useMemo, useRef } from "react";
import { useProposalPreview } from "../../hooks/useProposalPreview";
import { useGameStore } from "../../stores/gameStore";
import type { CodeProposalObject as CodeProposal } from "../../types/game";
import { flowHub } from "./flowHub";
import { formatProposalBillboard } from "./proposalBillboard";
import { proposalStatusVisual } from "./proposalStatusVisual";
import { WORLD_PX } from "./wordCloudMath";
import { wrapOrbLabel } from "./wrapOrbLabel";

type Props = {
  object: CodeProposal;
  player: [number, number, number];
  visibilityRadius: number;
  showPreview: boolean;
};

const ATTRACT_START = 6.5;
const ATTRACT_MAX = 0.78;
const ATTRACT_SMOOTH = 10;
const ORB_PX = WORLD_PX * 3.6;

function clamp(v: number, lo: number, hi: number): number {
  return Math.min(hi, Math.max(lo, v));
}

function phaseFromId(id: string): number {
  let h = 0;
  for (let i = 0; i < id.length; i++) h = (h * 31 + id.charCodeAt(i)) | 0;
  return ((h >>> 0) % 1000) / 1000;
}

export function CodeProposalObjectView({
  object,
  player,
  visibilityRadius,
  showPreview,
}: Props) {
  const sessionId = useGameStore((s) => s.sessionId);
  const preview = useProposalPreview(
    sessionId,
    object.id,
    object.proposalId,
    showPreview,
  );
  const root = useRef<HTMLDivElement>(null);
  const display = useRef({
    x: object.position[0],
    z: object.position[2],
  });

  useEffect(() => {
    display.current.x = object.position[0];
    display.current.z = object.position[2];
  }, [object.id, object.position[0], object.position[2]]);

  const visual = useMemo(
    () => proposalStatusVisual(object.status),
    [object.status],
  );
  const phase = useMemo(() => phaseFromId(object.id), [object.id]);

  const dist = useMemo(() => {
    const dx = object.position[0] - player[0];
    const dz = object.position[2] - player[2];
    return Math.hypot(dx, dz);
  }, [object.position, player]);

  const { subtitle, detail } = useMemo(
    () => formatProposalBillboard(object, showPreview, preview),
    [object, showPreview, preview],
  );
  const titleLines = useMemo(() => wrapOrbLabel(object.text), [object.text]);
  const subtitleLines = useMemo(
    () => wrapOrbLabel(subtitle, 2),
    [subtitle],
  );
  const detailLines = useMemo(
    () => (detail ? wrapOrbLabel(detail, 2) : null),
    [detail],
  );

  const close = dist < Math.min(5.5, visibilityRadius * 0.35);
  const nearT = clamp(1 - (dist - 2.2) / (12 - 2.2), 0, 1);

  useEffect(() => {
    let raf = 0;
    let last = performance.now();

    const tick = (now: number) => {
      raf = requestAnimationFrame(tick);
      if (!root.current) return;
      const dt = Math.min((now - last) / 1000, 0.05);
      last = now;

      const px = flowHub.ready ? flowHub.x : player[0];
      const pz = flowHub.ready ? flowHub.z : player[2];
      const ox = object.position[0];
      const oz = object.position[2];
      const dx = px - ox;
      const dz = pz - oz;
      const d = Math.hypot(dx, dz);

      let targetX = ox;
      let targetZ = oz;
      let attract = 0;
      if (d < ATTRACT_START && d > 1e-4) {
        attract = Math.pow(1 - d / ATTRACT_START, 1.65);
        targetX = ox + dx * attract * ATTRACT_MAX;
        targetZ = oz + dz * attract * ATTRACT_MAX;
      }

      const k = 1 - Math.exp(-ATTRACT_SMOOTH * dt);
      display.current.x += (targetX - display.current.x) * k;
      display.current.z += (targetZ - display.current.z) * k;

      const liveDist = Math.hypot(
        ox - (flowHub.ready ? flowHub.x : player[0]),
        oz - (flowHub.ready ? flowHub.z : player[2]),
      );
      const fade = clamp(1 - (liveDist - (visibilityRadius - 5)) / 5, 0, 1);
      const focus = 0.96 + nearT * 0.09;
      const suck = 1 + attract * 0.12;

      root.current.style.left = `${display.current.x * WORLD_PX}px`;
      root.current.style.top = `${display.current.z * WORLD_PX}px`;
      root.current.style.opacity = String(fade * visual.opacity);
      root.current.style.transform = `translate(-50%, -50%) scale(${focus * suck})`;
      root.current.style.visibility = fade > 0.04 ? "visible" : "hidden";
    };

    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [
    nearT,
    object.position,
    player,
    visibilityRadius,
    visual.opacity,
  ]);

  if (dist > visibilityRadius + 2) return null;

  const glow = `radial-gradient(circle at 50% 50%,
    ${visual.color}cc 0%,
    ${visual.color}99 28%,
    ${visual.accent}55 52%,
    ${visual.accent}18 72%,
    transparent 100%)`;

  return (
    <div
      ref={root}
      className="map-orb map-orb--fix"
      style={{
        left: object.position[0] * WORLD_PX,
        top: object.position[2] * WORLD_PX,
        width: ORB_PX,
        height: ORB_PX,
        background: glow,
        animationDelay: `${phase * -2.4}s`,
      }}
    >
      <div className="map-orb-label">
        <div className="map-orb-title">{titleLines}</div>
        {close && (showPreview || object.status === "failed") ? (
          <div
            className={`map-orb-sub${object.status === "failed" ? " is-failed" : ""}`}
          >
            {subtitleLines}
          </div>
        ) : null}
        {close && detailLines && showPreview ? (
          <div className="map-orb-detail">{detailLines}</div>
        ) : null}
      </div>
    </div>
  );
}
