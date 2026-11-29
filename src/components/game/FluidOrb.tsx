import { useFrame } from "@react-three/fiber";
import { useRef, type MutableRefObject } from "react";
import * as THREE from "three";
import { useRadialGlow } from "./radialGlow";

export type FluidOrbMotion = {
  attract: number;
  dir: [number, number];
};

type FluidOrbProps = {
  color: string;
  accent?: string;
  size?: number;
  opacity?: number;
  /** Stable phase offset so neighboring orbs don't sync. */
  phase?: number;
  /** Live attract amount / pull direction (updated by parent each frame). */
  motion?: MutableRefObject<FluidOrbMotion>;
};

/**
 * Layered soft blobs with squash / drift — reads as liquid on the map.
 */
export function FluidOrb({
  color,
  accent,
  size = 2.4,
  opacity = 1,
  phase = 0,
  motion,
}: FluidOrbProps) {
  const wash = useRef<THREE.Mesh>(null);
  const body = useRef<THREE.Mesh>(null);
  const lobe = useRef<THREE.Mesh>(null);
  const core = useRef<THREE.Mesh>(null);

  const washTex = useRadialGlow(accent ?? color, {
    centerAlpha: 0.55,
    midStop: 0.3,
    feather: 0.58,
  });
  const bodyTex = useRadialGlow(color, {
    centerAlpha: 0.78,
    midStop: 0.36,
    feather: 0.42,
  });
  const coreTex = useRadialGlow(color, {
    size: 96,
    centerAlpha: 0.7,
    midStop: 0.42,
    feather: 0.35,
  });

  useFrame(({ clock }) => {
    const t = clock.elapsedTime * 0.85 + phase;
    const a = THREE.MathUtils.clamp(motion?.current.attract ?? 0, 0, 1);
    const dirX = motion?.current.dir[0] ?? 0;
    const dirZ = motion?.current.dir[1] ?? 0;
    const stretch = 1 + a * 0.28;
    const squash = 1 - a * 0.12;
    const dirLen = Math.hypot(dirX, dirZ);
    const nx = dirLen > 1e-4 ? dirX / dirLen : 0;
    const nz = dirLen > 1e-4 ? dirZ / dirLen : 0;

    if (wash.current) {
      const sx =
        (1.08 + Math.sin(t * 0.7) * 0.1) * (dirLen > 1e-4 ? stretch : 1);
      const sz = (1.08 + Math.cos(t * 0.55) * 0.12) * squash;
      wash.current.scale.set(sx * size, 1, sz * size);
      wash.current.rotation.z = Math.sin(t * 0.35) * 0.18;
      const mat = wash.current.material as THREE.MeshBasicMaterial;
      mat.opacity = opacity * (0.72 + Math.sin(t * 0.9) * 0.05);
    }

    if (body.current) {
      const sx = (0.72 + Math.sin(t * 1.1 + 0.4) * 0.09) * squash;
      const sz = (0.72 + Math.cos(t * 0.95) * 0.1) * (1 + a * 0.15);
      body.current.scale.set(sx * size, 1, sz * size);
      body.current.rotation.z = Math.cos(t * 0.42) * 0.22;
      body.current.position.x = Math.sin(t * 0.6) * 0.04 * size;
      body.current.position.z = Math.cos(t * 0.5) * 0.035 * size;
      const mat = body.current.material as THREE.MeshBasicMaterial;
      mat.opacity = opacity * (0.92 + a * 0.08);
    }

    if (lobe.current) {
      const orbit = 0.16 + Math.sin(t * 0.8) * 0.05;
      lobe.current.position.x =
        Math.cos(t * 0.9) * orbit * size + nx * a * 0.12 * size;
      lobe.current.position.z =
        Math.sin(t * 0.75) * orbit * size + nz * a * 0.12 * size;
      const ls = 0.38 + Math.sin(t * 1.3) * 0.06;
      lobe.current.scale.set(ls * size, 1, ls * 1.15 * size);
      lobe.current.rotation.z = t * 0.25;
      const mat = lobe.current.material as THREE.MeshBasicMaterial;
      mat.opacity = opacity * (0.55 + Math.sin(t * 1.2) * 0.08);
    }

    if (core.current) {
      const breathe = 0.32 + Math.sin(t * 1.4) * 0.035;
      core.current.scale.set(breathe * size, 1, breathe * size);
      core.current.position.x = Math.sin(t * 0.45) * 0.02 * size;
      core.current.position.z = Math.cos(t * 0.4) * 0.02 * size;
      const mat = core.current.material as THREE.MeshBasicMaterial;
      mat.opacity = opacity;
    }
  });

  return (
    <group>
      <mesh ref={wash} rotation={[-Math.PI / 2, 0, 0]} position={[0, 0, 0]}>
        <planeGeometry args={[1, 1]} />
        <meshBasicMaterial
          map={washTex}
          transparent
          opacity={0.55}
          depthWrite={false}
        />
      </mesh>
      <mesh ref={body} rotation={[-Math.PI / 2, 0, 0]} position={[0, 0.01, 0]}>
        <planeGeometry args={[1, 1]} />
        <meshBasicMaterial
          map={bodyTex}
          transparent
          opacity={0.72}
          depthWrite={false}
        />
      </mesh>
      <mesh ref={lobe} rotation={[-Math.PI / 2, 0, 0]} position={[0, 0.015, 0]}>
        <planeGeometry args={[1, 1]} />
        <meshBasicMaterial
          map={washTex}
          transparent
          opacity={0.4}
          depthWrite={false}
        />
      </mesh>
      <mesh ref={core} rotation={[-Math.PI / 2, 0, 0]} position={[0, 0.02, 0]}>
        <planeGeometry args={[1, 1]} />
        <meshBasicMaterial
          map={coreTex}
          transparent
          opacity={0.85}
          depthWrite={false}
        />
      </mesh>
    </group>
  );
}
