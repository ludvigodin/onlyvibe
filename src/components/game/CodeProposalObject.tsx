import { Billboard, Text } from "@react-three/drei";
import { useFrame } from "@react-three/fiber";
import { useMemo, useRef } from "react";
import * as THREE from "three";
import { useProposalPreview } from "../../hooks/useProposalPreview";
import { useGameStore } from "../../stores/gameStore";
import type { CodeProposalObject as CodeProposal } from "../../types/game";
import { formatProposalBillboard } from "./proposalBillboard";
import { proposalStatusVisual } from "./proposalStatusVisual";
import { EYE_HEIGHT, wordWorldY } from "./wordCloudMath";

type Props = {
  object: CodeProposal;
  player: [number, number, number];
  visibilityRadius: number;
  showPreview: boolean;
};

const TITLE_FAR = 0.28;
const TITLE_NEAR = 0.42;
const NEAR_DIST = 2.2;
const FAR_DIST = 12;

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
  const glow = useRef<THREE.Mesh>(null);
  const visual = useMemo(
    () => proposalStatusVisual(object.status),
    [object.status],
  );
  const baseY = wordWorldY(object.id);

  const dist = useMemo(() => {
    const dx = object.position[0] - player[0];
    const dy = baseY - (player[1] + EYE_HEIGHT);
    const dz = object.position[2] - player[2];
    return Math.hypot(dx, dy, dz);
  }, [object.position, player, baseY]);

  const { subtitle, detail } = useMemo(
    () => formatProposalBillboard(object, showPreview, preview),
    [object, showPreview, preview],
  );

  const nearT = THREE.MathUtils.clamp(
    1 - (dist - NEAR_DIST) / (FAR_DIST - NEAR_DIST),
    0,
    1,
  );
  const titleSize = THREE.MathUtils.lerp(TITLE_FAR, TITLE_NEAR, nearT);
  const close = dist < Math.min(5.5, visibilityRadius * 0.35);

  useFrame(({ clock }) => {
    if (!root.current) return;
    const t = clock.elapsedTime * 1.4 + object.position[0] * 0.3;
    root.current.position.y = baseY + Math.sin(t) * (0.05 + visual.bob * 0.3);

    const fade = THREE.MathUtils.clamp(
      1 - (dist - (visibilityRadius - 5)) / 5,
      0,
      1,
    );
    const focus = THREE.MathUtils.lerp(0.92, 1.1, nearT);
    root.current.visible = fade > 0.04;
    root.current.scale.setScalar(focus * (0.92 + fade * 0.08));

    if (glow.current) {
      const mat = glow.current.material as THREE.MeshBasicMaterial;
      mat.opacity = fade * 0.22 * visual.opacity * (0.45 + nearT * 0.55);
    }
  });

  if (dist > visibilityRadius + 2) return null;

  return (
    <group ref={root} position={[object.position[0], baseY, object.position[2]]}>
      <mesh ref={glow}>
        <sphereGeometry args={[0.16, 12, 12]} />
        <meshBasicMaterial
          color={visual.color}
          transparent
          opacity={0.22}
          depthWrite={false}
        />
      </mesh>
      <Billboard follow>
        <Text
          position={[0, 0.2, 0]}
          fontSize={titleSize}
          color="#1a2228"
          anchorX="center"
          anchorY="middle"
          maxWidth={5.5}
          outlineWidth={0.028}
          outlineColor="#f4f8fb"
        >
          {object.text}
        </Text>
        {close && (showPreview || object.status === "failed") ? (
          <Text
            position={[0, 0.52, 0]}
            fontSize={0.14}
            color={object.status === "failed" ? "#8b3030" : "#33404a"}
            anchorX="center"
            anchorY="middle"
            maxWidth={5}
            outlineWidth={0.012}
            outlineColor="#f4f8fb"
          >
            {subtitle}
          </Text>
        ) : null}
        {close && detail && showPreview ? (
          <Text
            position={[0, 0.72, 0]}
            fontSize={0.12}
            color="#4a5862"
            anchorX="center"
            anchorY="middle"
            maxWidth={5.2}
            outlineWidth={0.01}
            outlineColor="#f4f8fb"
          >
            {detail}
          </Text>
        ) : null}
      </Billboard>
    </group>
  );
}
