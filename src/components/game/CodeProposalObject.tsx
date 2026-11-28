import { Text } from "@react-three/drei";
import { useFrame } from "@react-three/fiber";
import { useMemo, useRef } from "react";
import * as THREE from "three";
import type { CodeProposalObject as CodeProposal } from "../../types/game";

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
  const ref = useRef<THREE.Group>(null);
  const ready = object.status === "ready";
  const applying = object.status === "applying";
  const color = ready ? "#3d7ea6" : applying ? "#c4922a" : "#7a868f";
  const accent = ready ? "#9ec9e0" : applying ? "#efd29a" : "#c5ccd1";

  const dist = useMemo(() => {
    const dx = object.position[0] - player[0];
    const dz = object.position[2] - player[2];
    return Math.hypot(dx, dz);
  }, [object.position, player]);

  useFrame(({ clock }) => {
    if (!ref.current) return;
    const t = clock.elapsedTime * 2 + object.position[0];
    ref.current.position.y = 0.55 + Math.sin(t) * (ready ? 0.09 : 0.03);
    ref.current.rotation.y = Math.sin(t * 0.35) * 0.15;

    const fade = THREE.MathUtils.clamp(
      1 - (dist - (visibilityRadius - 4)) / 4,
      0,
      1,
    );
    ref.current.visible = fade > 0.02;
    ref.current.traverse((child) => {
      if (child instanceof THREE.Mesh && child.material) {
        const mat = child.material as THREE.MeshStandardMaterial;
        if ("opacity" in mat) {
          mat.transparent = true;
          mat.opacity = fade * (ready || applying ? 1 : 0.55);
        }
      }
    });
  });

  if (dist > visibilityRadius + 1) return null;

  const lineDelta = `+${object.addedLines}/-${object.removedLines}`;
  const subtitle = showPreview
    ? `${object.path} · ${lineDelta}`
    : object.path;

  return (
    <group ref={ref} position={[object.position[0], 0.55, object.position[2]]}>
      <mesh rotation={[-Math.PI / 2, 0, 0]} position={[0, -0.52, 0]}>
        <ringGeometry args={[0.22, 0.4, 24]} />
        <meshStandardMaterial color={accent} emissive={color} emissiveIntensity={0.14} />
      </mesh>
      <mesh castShadow>
        <boxGeometry args={[0.42, 0.42, 0.42]} />
        <meshStandardMaterial
          color={color}
          emissive={color}
          emissiveIntensity={ready ? 0.24 : 0.08}
          roughness={0.4}
          metalness={0.12}
        />
      </mesh>
      <mesh position={[0, 0.02, 0]}>
        <boxGeometry args={[0.18, 0.18, 0.18]} />
        <meshStandardMaterial color="#f4f8fb" emissive={accent} emissiveIntensity={0.35} />
      </mesh>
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
        color="#33404a"
        anchorX="center"
        anchorY="middle"
        maxWidth={6}
        outlineWidth={0.02}
        outlineColor="#f4f8fb"
      >
        {subtitle}
      </Text>
    </group>
  );
}
