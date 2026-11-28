import { Billboard, Text } from "@react-three/drei";
import { useFrame } from "@react-three/fiber";
import { useRef } from "react";
import * as THREE from "three";
import type { ActionObject as ActionObjectType } from "../../types/game";

type Props = {
  object: ActionObjectType;
  player: [number, number, number];
  visibilityRadius: number;
  pendingCount: number;
};

export function ActionObjectView({
  object,
  player,
  visibilityRadius,
  pendingCount,
}: Props) {
  const root = useRef<THREE.Group>(null);
  const mesh = useRef<THREE.Group>(null);
  const ring = useRef<THREE.Mesh>(null);
  const dx = object.position[0] - player[0];
  const dz = object.position[2] - player[2];
  const dist = Math.hypot(dx, dz);
  const available = pendingCount > 0 && object.status === "available";
  const color =
    available ? "#d97757" : object.status === "running" ? "#e6b422" : "#8a8f8a";

  useFrame(({ clock }) => {
    if (!root.current || !mesh.current) return;
    const t = clock.elapsedTime;
    mesh.current.rotation.y = t * 0.55;
    root.current.position.y = 0.85 + Math.sin(t * 1.6) * 0.12;
    if (ring.current) {
      ring.current.rotation.z = t * 0.8;
      ring.current.scale.setScalar(1 + Math.sin(t * 2.2) * 0.06);
    }
  });

  if (dist > visibilityRadius + 2) return null;

  return (
    <group ref={root} position={[object.position[0], 0.85, object.position[2]]}>
      <group ref={mesh}>
        <mesh rotation={[-Math.PI / 2, 0, 0]} position={[0, -0.78, 0]}>
          <circleGeometry args={[0.55, 28]} />
          <meshStandardMaterial
            color={color}
            transparent
            opacity={available ? 0.28 : 0.1}
            emissive={color}
            emissiveIntensity={available ? 0.25 : 0.05}
          />
        </mesh>
        <mesh ref={ring} castShadow>
          <torusGeometry args={[0.42, 0.045, 10, 32]} />
          <meshStandardMaterial
            color={color}
            emissive={color}
            emissiveIntensity={available ? 0.45 : 0.08}
            roughness={0.3}
          />
        </mesh>
        <mesh castShadow>
          <octahedronGeometry args={[0.38, 0]} />
          <meshStandardMaterial
            color={color}
            emissive={color}
            emissiveIntensity={available ? 0.4 : 0.06}
            roughness={0.28}
            metalness={0.15}
          />
        </mesh>
      </group>
      <Billboard follow lockZ={false}>
        <Text
          position={[0, 0.9, 0]}
          fontSize={0.3}
          color="#1c2420"
          anchorX="center"
          anchorY="middle"
          outlineWidth={0.025}
          outlineColor="#f7faf6"
        >
          {pendingCount > 0 ? "Commit" : "Commit (empty)"}
        </Text>
      </Billboard>
    </group>
  );
}
