import { Text } from "@react-three/drei";
import { useFrame } from "@react-three/fiber";
import { useMemo, useRef } from "react";
import * as THREE from "three";
import type { TextObject } from "../../types/game";

type Props = {
  object: TextObject;
  player: [number, number, number];
  visibilityRadius: number;
};

export function WordObject({ object, player, visibilityRadius }: Props) {
  const ref = useRef<THREE.Group>(null);
  const color = "#5fa88c";
  const accent = "#a8d4c2";

  const dist = useMemo(() => {
    const dx = object.position[0] - player[0];
    const dz = object.position[2] - player[2];
    return Math.hypot(dx, dz);
  }, [object.position, player]);

  useFrame(({ clock }) => {
    if (!ref.current) return;
    const t = clock.elapsedTime * 2 + object.position[0];
    ref.current.position.y = 0.55 + Math.sin(t) * 0.09;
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
          mat.opacity = fade;
        }
      }
    });
  });

  if (dist > visibilityRadius + 1) return null;

  return (
    <group ref={ref} position={[object.position[0], 0.55, object.position[2]]}>
      <mesh rotation={[-Math.PI / 2, 0, 0]} position={[0, -0.52, 0]}>
        <ringGeometry args={[0.22, 0.38, 24]} />
        <meshStandardMaterial color={accent} emissive={color} emissiveIntensity={0.12} />
      </mesh>
      <mesh castShadow>
        <icosahedronGeometry args={[0.26, 0]} />
        <meshStandardMaterial
          color={color}
          emissive={color}
          emissiveIntensity={0.22}
          roughness={0.35}
          metalness={0.1}
        />
      </mesh>
      <mesh position={[0, 0.02, 0]}>
        <sphereGeometry args={[0.1, 12, 12]} />
        <meshStandardMaterial color="#f7faf6" emissive={accent} emissiveIntensity={0.4} />
      </mesh>
      <Text
        position={[0, 0.72, 0]}
        fontSize={0.48}
        color="#1c2420"
        anchorX="center"
        anchorY="middle"
        maxWidth={5.5}
        outlineWidth={0.035}
        outlineColor="#f7faf6"
      >
        {object.text}
      </Text>
    </group>
  );
}
