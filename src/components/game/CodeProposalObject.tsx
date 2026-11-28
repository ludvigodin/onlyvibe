import { Billboard, Text } from "@react-three/drei";
import { useFrame } from "@react-three/fiber";
import { useMemo, useRef } from "react";
import * as THREE from "three";
import { useProposalPreview } from "../../hooks/useProposalPreview";
import { useGameStore } from "../../stores/gameStore";
import type { CodeProposalObject as CodeProposal } from "../../types/game";
import { formatProposalBillboard } from "./proposalBillboard";
import { proposalStatusVisual } from "./proposalStatusVisual";

type Props = {
  object: CodeProposal;
  player: [number, number, number];
  visibilityRadius: number;
  showPreview: boolean;
};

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
  const mesh = useRef<THREE.Group>(null);
  const visual = useMemo(
    () => proposalStatusVisual(object.status),
    [object.status],
  );

  const dist = useMemo(() => {
    const dx = object.position[0] - player[0];
    const dz = object.position[2] - player[2];
    return Math.hypot(dx, dz);
  }, [object.position, player]);

  const { subtitle, detail } = useMemo(
    () => formatProposalBillboard(object, showPreview, preview),
    [object, showPreview, preview],
  );

  useFrame(({ clock }) => {
    if (!root.current || !mesh.current) return;
    const t = clock.elapsedTime * 2 + object.position[0];
    root.current.position.y = 0.55 + Math.sin(t) * visual.bob;
    mesh.current.rotation.y = Math.sin(t * 0.35) * visual.spin;

    const fade = THREE.MathUtils.clamp(
      1 - (dist - (visibilityRadius - 4)) / 4,
      0,
      1,
    );
    root.current.visible = fade > 0.02;
    mesh.current.traverse((child) => {
      if (child instanceof THREE.Mesh && child.material) {
        const mat = child.material as THREE.MeshStandardMaterial;
        if ("opacity" in mat) {
          mat.transparent = true;
          mat.opacity = fade * visual.opacity;
        }
      }
    });
  });

  if (dist > visibilityRadius + 1) return null;

  return (
    <group ref={root} position={[object.position[0], 0.55, object.position[2]]}>
      <group ref={mesh}>
        <mesh rotation={[-Math.PI / 2, 0, 0]} position={[0, -0.52, 0]}>
          <ringGeometry args={[0.22, 0.4, 24]} />
          <meshStandardMaterial
            color={visual.accent}
            emissive={visual.color}
            emissiveIntensity={visual.emissive * 0.6}
          />
        </mesh>
        <mesh castShadow>
          <boxGeometry args={[0.42, 0.42, 0.42]} />
          <meshStandardMaterial
            color={visual.color}
            emissive={visual.color}
            emissiveIntensity={visual.emissive}
            roughness={0.4}
            metalness={0.12}
          />
        </mesh>
        <mesh position={[0, 0.02, 0]}>
          <boxGeometry args={[0.18, 0.18, 0.18]} />
          <meshStandardMaterial
            color="#f4f8fb"
            emissive={visual.accent}
            emissiveIntensity={visual.emissive + 0.12}
          />
        </mesh>
      </group>
      <Billboard follow lockZ={false}>
        <Text
          position={[0, 0.78, 0]}
          fontSize={0.42}
          color="#1a2228"
          anchorX="center"
          anchorY="middle"
          maxWidth={5.5}
          outlineWidth={0.035}
          outlineColor="#f4f8fb"
        >
          {object.text}
        </Text>
        <Text
          position={[0, 1.18, 0]}
          fontSize={0.26}
          color={object.status === "failed" ? "#8b3030" : "#33404a"}
          anchorX="center"
          anchorY="middle"
          maxWidth={6}
          outlineWidth={0.02}
          outlineColor="#f4f8fb"
        >
          {subtitle}
        </Text>
        {detail ? (
          <Text
            position={[0, 1.48, 0]}
            fontSize={0.22}
            color="#4a5862"
            anchorX="center"
            anchorY="middle"
            maxWidth={6.5}
            outlineWidth={0.018}
            outlineColor="#f4f8fb"
          >
            {detail}
          </Text>
        ) : null}
      </Billboard>
    </group>
  );
}
