import { Billboard, Text } from "@react-three/drei";
import { useFrame } from "@react-three/fiber";
import { useEffect, useMemo, useRef } from "react";
import * as THREE from "three";
import { useProposalPreview } from "../../hooks/useProposalPreview";
import { useGameStore } from "../../stores/gameStore";
import type { CodeProposalObject as CodeProposal } from "../../types/game";
import { FluidOrb, type FluidOrbMotion } from "./FluidOrb";
import { flowHub } from "./flowHub";
import { formatProposalBillboard } from "./proposalBillboard";
import { proposalStatusVisual } from "./proposalStatusVisual";
import { MARKER_Y } from "./wordCloudMath";
import { wrapOrbLabel } from "./wrapOrbLabel";

type Props = {
  object: CodeProposal;
  player: [number, number, number];
  visibilityRadius: number;
  showPreview: boolean;
};

const ORB_SIZE = 3.6;
const TITLE_FAR = 0.26;
const TITLE_NEAR = 0.34;
const NEAR_DIST = 2.2;
const FAR_DIST = 12;
const LABEL_WIDTH = ORB_SIZE * 0.52;
/** Start sliding the orb toward the player inside this XZ radius. */
const ATTRACT_START = 6.5;
/** How much of the player gap to close at point-blank. */
const ATTRACT_MAX = 0.78;
const ATTRACT_SMOOTH = 10;

function phaseFromId(id: string): number {
  let h = 0;
  for (let i = 0; i < id.length; i++) h = (h * 31 + id.charCodeAt(i)) | 0;
  return ((h >>> 0) % 1000) / 1000 * Math.PI * 2;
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
  const root = useRef<THREE.Group>(null);
  const display = useRef({
    x: object.position[0],
    z: object.position[2],
  });
  const motion = useRef<FluidOrbMotion>({ attract: 0, dir: [0, 0] });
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

  const nearT = THREE.MathUtils.clamp(
    1 - (dist - NEAR_DIST) / (FAR_DIST - NEAR_DIST),
    0,
    1,
  );
  const titleSize = THREE.MathUtils.lerp(TITLE_FAR, TITLE_NEAR, nearT);
  const close = dist < Math.min(5.5, visibilityRadius * 0.35);

  useFrame((_, delta) => {
    if (!root.current) return;
    const dt = Math.min(delta, 0.05);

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
    // Soft settle — slight ease so approach feels liquid, not snapped.
    root.current.position.set(display.current.x, MARKER_Y, display.current.z);

    motion.current.attract = attract;
    motion.current.dir = d > 1e-4 ? [dx / d, dz / d] : [0, 0];

    const fade = THREE.MathUtils.clamp(
      1 - (dist - (visibilityRadius - 5)) / 5,
      0,
      1,
    );
    const focus = THREE.MathUtils.lerp(0.96, 1.05, nearT);
    root.current.visible = fade > 0.04;
    root.current.scale.setScalar(focus * (0.95 + fade * 0.05));
  });

  if (dist > visibilityRadius + 2) return null;

  return (
    <group
      ref={root}
      position={[object.position[0], MARKER_Y, object.position[2]]}
    >
      <FluidOrb
        color={visual.color}
        accent={visual.accent}
        size={ORB_SIZE}
        opacity={visual.opacity}
        phase={phase}
        motion={motion}
      />
      <Billboard follow position={[0, 0.06, 0]}>
        <Text
          position={[
            0,
            close && (showPreview || object.status === "failed") ? 0.14 : 0,
            0,
          ]}
          fontSize={titleSize}
          color="#0a0e12"
          anchorX="center"
          anchorY="middle"
          textAlign="center"
          lineHeight={1.08}
          maxWidth={LABEL_WIDTH}
          outlineWidth={0.028}
          outlineColor="#ffffff"
          overflowWrap="break-word"
        >
          {titleLines}
        </Text>
        {close && (showPreview || object.status === "failed") ? (
          <Text
            position={[0, -0.38, 0]}
            fontSize={0.15}
            color={object.status === "failed" ? "#9a1010" : "#1a2228"}
            anchorX="center"
            anchorY="middle"
            textAlign="center"
            lineHeight={1.08}
            maxWidth={LABEL_WIDTH}
            outlineWidth={0.014}
            outlineColor="#ffffff"
            overflowWrap="break-word"
          >
            {subtitleLines}
          </Text>
        ) : null}
        {close && detailLines && showPreview ? (
          <Text
            position={[0, -0.64, 0]}
            fontSize={0.12}
            color="#2a333c"
            anchorX="center"
            anchorY="middle"
            textAlign="center"
            lineHeight={1.08}
            maxWidth={LABEL_WIDTH}
            outlineWidth={0.01}
            outlineColor="#ffffff"
            overflowWrap="break-word"
          >
            {detailLines}
          </Text>
        ) : null}
      </Billboard>
    </group>
  );
}
