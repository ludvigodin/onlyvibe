import { useFrame } from "@react-three/fiber";
import { useRef } from "react";
import * as THREE from "three";
import { useGameStore } from "../../stores/gameStore";

const keys = new Set<string>();

if (typeof window !== "undefined") {
  window.addEventListener("keydown", (e) => {
    keys.add(e.key.toLowerCase());
  });
  window.addEventListener("keyup", (e) => {
    keys.delete(e.key.toLowerCase());
  });
}

const SKIN = "#e8c4a8";
const HAIR = "#3a2f28";
const SHIRT = "#2a6b4a";
const SHIRT_DARK = "#1f5138";
const PANTS = "#2c3530";
const SHOE = "#1a1f1c";

type PlayerProps = {
  onMoved: (pos: [number, number, number], distanceDelta: number) => void;
};

export function Player({ onMoved }: PlayerProps) {
  const group = useRef<THREE.Group>(null);
  const body = useRef<THREE.Group>(null);
  const leftArm = useRef<THREE.Group>(null);
  const rightArm = useRef<THREE.Group>(null);
  const leftLeg = useRef<THREE.Group>(null);
  const rightLeg = useRef<THREE.Group>(null);
  const gait = useRef(0);
  const speed = useGameStore((s) => s.constants.speed);
  const start = useGameStore.getState().position;

  useFrame((_, delta) => {
    if (!group.current || !body.current) return;
    let x = 0;
    let z = 0;
    if (keys.has("w") || keys.has("arrowup")) z -= 1;
    if (keys.has("s") || keys.has("arrowdown")) z += 1;
    if (keys.has("a") || keys.has("arrowleft")) x -= 1;
    if (keys.has("d") || keys.has("arrowright")) x += 1;

    const len = Math.hypot(x, z);
    let distanceDelta = 0;
    const moving = len > 0;

    if (moving) {
      x /= len;
      z /= len;
      const step = speed * delta;
      group.current.position.x += x * step;
      group.current.position.z += z * step;
      distanceDelta = step;
      gait.current += delta * 10;
      group.current.rotation.y = Math.atan2(x, z);
    } else {
      gait.current *= 0.85;
    }

    const swing = moving ? Math.sin(gait.current) : 0;
    const bob = moving ? Math.abs(Math.sin(gait.current * 2)) * 0.04 : 0;
    body.current.position.y = bob;

    if (leftArm.current) leftArm.current.rotation.x = swing * 0.7;
    if (rightArm.current) rightArm.current.rotation.x = -swing * 0.7;
    if (leftLeg.current) leftLeg.current.rotation.x = -swing * 0.55;
    if (rightLeg.current) rightLeg.current.rotation.x = swing * 0.55;

    const pos = group.current.position;
    onMoved([pos.x, pos.y, pos.z], distanceDelta);
  });

  return (
    <group ref={group} position={start}>
      <group ref={body}>
        {/* shadow disc */}
        <mesh rotation={[-Math.PI / 2, 0, 0]} position={[0, 0.02, 0]} receiveShadow>
          <circleGeometry args={[0.38, 24]} />
          <meshBasicMaterial color="#1c2420" transparent opacity={0.18} />
        </mesh>

        {/* legs */}
        <group ref={leftLeg} position={[-0.12, 0.55, 0]}>
          <mesh position={[0, -0.28, 0]} castShadow>
            <capsuleGeometry args={[0.07, 0.38, 4, 8]} />
            <meshStandardMaterial color={PANTS} roughness={0.85} />
          </mesh>
          <mesh position={[0, -0.52, 0.04]} castShadow>
            <boxGeometry args={[0.14, 0.08, 0.22]} />
            <meshStandardMaterial color={SHOE} roughness={0.9} />
          </mesh>
        </group>
        <group ref={rightLeg} position={[0.12, 0.55, 0]}>
          <mesh position={[0, -0.28, 0]} castShadow>
            <capsuleGeometry args={[0.07, 0.38, 4, 8]} />
            <meshStandardMaterial color={PANTS} roughness={0.85} />
          </mesh>
          <mesh position={[0, -0.52, 0.04]} castShadow>
            <boxGeometry args={[0.14, 0.08, 0.22]} />
            <meshStandardMaterial color={SHOE} roughness={0.9} />
          </mesh>
        </group>

        {/* torso */}
        <mesh position={[0, 0.95, 0]} castShadow>
          <capsuleGeometry args={[0.2, 0.42, 6, 12]} />
          <meshStandardMaterial color={SHIRT} roughness={0.7} />
        </mesh>
        <mesh position={[0, 1.12, 0.02]} castShadow>
          <boxGeometry args={[0.36, 0.12, 0.28]} />
          <meshStandardMaterial color={SHIRT_DARK} roughness={0.75} />
        </mesh>

        {/* arms */}
        <group ref={leftArm} position={[-0.28, 1.12, 0]}>
          <mesh position={[0, -0.22, 0]} castShadow>
            <capsuleGeometry args={[0.055, 0.34, 4, 8]} />
            <meshStandardMaterial color={SHIRT} roughness={0.7} />
          </mesh>
          <mesh position={[0, -0.42, 0]} castShadow>
            <sphereGeometry args={[0.06, 10, 10]} />
            <meshStandardMaterial color={SKIN} roughness={0.65} />
          </mesh>
        </group>
        <group ref={rightArm} position={[0.28, 1.12, 0]}>
          <mesh position={[0, -0.22, 0]} castShadow>
            <capsuleGeometry args={[0.055, 0.34, 4, 8]} />
            <meshStandardMaterial color={SHIRT} roughness={0.7} />
          </mesh>
          <mesh position={[0, -0.42, 0]} castShadow>
            <sphereGeometry args={[0.06, 10, 10]} />
            <meshStandardMaterial color={SKIN} roughness={0.65} />
          </mesh>
        </group>

        {/* head */}
        <mesh position={[0, 1.48, 0]} castShadow>
          <sphereGeometry args={[0.2, 20, 20]} />
          <meshStandardMaterial color={SKIN} roughness={0.55} />
        </mesh>
        {/* hair cap */}
        <mesh position={[0, 1.58, -0.02]} castShadow>
          <sphereGeometry args={[0.195, 16, 12, 0, Math.PI * 2, 0, Math.PI * 0.55]} />
          <meshStandardMaterial color={HAIR} roughness={0.9} />
        </mesh>
        {/* eyes */}
        <mesh position={[-0.07, 1.5, 0.16]}>
          <sphereGeometry args={[0.028, 8, 8]} />
          <meshStandardMaterial color="#1c2420" />
        </mesh>
        <mesh position={[0.07, 1.5, 0.16]}>
          <sphereGeometry args={[0.028, 8, 8]} />
          <meshStandardMaterial color="#1c2420" />
        </mesh>
      </group>
    </group>
  );
}
