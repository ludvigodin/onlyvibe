import { useFrame } from "@react-three/fiber";
import { useEffect, useRef } from "react";
import * as THREE from "three";
import { useGameStore } from "../../stores/gameStore";
import { FluidOrb } from "./FluidOrb";
import { flowHub } from "./flowHub";
import { bindFlowKeys, readFlowInput } from "./inputKeys";

const THRUST_BLEND = 14;
const DRAG = 3.5;
const MAX_SPEED_FACTOR = 1.15;
const MIN_PACE = 0.6;
const PACE_SMOOTH = 3.2;
const MOVE_EPS = 1e-4;
const FACE_EPS = 0.04;

type FlowMoteProps = {
  onMoved: (pos: [number, number, number], distanceDelta: number) => void;
};

function targetPace(
  readyCount: number,
  targetReady: number,
  generationStatus: string | null,
  mutating: boolean,
): number {
  const target = Math.max(1, targetReady);
  const fill = Math.min(1, readyCount / target);
  let pace = MIN_PACE + (1 - MIN_PACE) * Math.pow(fill, 0.55);

  if (generationStatus === "generating") {
    pace = Math.min(pace, 0.7);
  } else if (
    generationStatus === "paused" ||
    generationStatus === "needs_openai_key" ||
    generationStatus === "needs_opencode" ||
    (generationStatus != null && generationStatus.startsWith("error:"))
  ) {
    pace = Math.min(pace, 0.75);
  }

  if (mutating) {
    pace = Math.min(pace, 0.75);
  }

  return Math.max(MIN_PACE, Math.min(1, pace));
}

/** Visible org avatar moving on the XZ plane (world-fixed WASD). */
export function FlowMote({ onMoved }: FlowMoteProps) {
  const group = useRef<THREE.Group>(null);
  const pos = useRef(new THREE.Vector3(...useGameStore.getState().position));
  const vel = useRef(new THREE.Vector3());
  const facing = useRef(0);
  const pace = useRef(1);
  const onMovedRef = useRef(onMoved);
  const lastReportedSpeed = useRef(-1);
  const speedReportAccum = useRef(0);
  const maxSpeed = useGameStore((s) => s.constants.speed);
  const targetReady = useGameStore((s) => s.constants.targetReadyProposals ?? 10);
  const setWalkSpeed = useGameStore((s) => s.setWalkSpeed);

  onMovedRef.current = onMoved;

  useEffect(() => bindFlowKeys(), []);

  // Keep local pose aligned if the walk is (re)loaded.
  useEffect(() => {
    const unsub = useGameStore.subscribe((state, prev) => {
      if (state.sessionId !== prev.sessionId || state.screen !== prev.screen) {
        pos.current.set(state.position[0], 0, state.position[2]);
        vel.current.set(0, 0, 0);
        flowHub.x = state.position[0];
        flowHub.y = 0;
        flowHub.z = state.position[2];
        flowHub.ready = true;
      }
    });
    const p = useGameStore.getState().position;
    pos.current.set(p[0], 0, p[2]);
    flowHub.x = p[0];
    flowHub.y = 0;
    flowHub.z = p[2];
    flowHub.ready = true;
    return unsub;
  }, []);

  useFrame((_, delta) => {
    const dt = Math.min(delta, 0.05);
    const input = readFlowInput();
    const state = useGameStore.getState();
    const readyCount = state.objects.filter(
      (o) => o.type === "proposal" && o.status === "ready",
    ).length;
    const desiredPace = targetPace(
      readyCount,
      targetReady,
      state.generationStatus,
      state.mutating,
    );
    pace.current += (desiredPace - pace.current) * (1 - Math.exp(-PACE_SMOOTH * dt));

    const cap = Math.max(3, maxSpeed || 5.5) * MAX_SPEED_FACTOR * pace.current;

    // World-fixed axes: W = −Z (screen up), A = −X, D = +X, S = +Z.
    const wish = new THREE.Vector3(
      (input.right || 0) - (input.left || 0),
      0,
      (input.backward || 0) - (input.forward || 0),
    );

    if (wish.lengthSq() > 1e-6) {
      wish.normalize().multiplyScalar(cap);
      const k = 1 - Math.exp(-THRUST_BLEND * dt);
      vel.current.x += (wish.x - vel.current.x) * k;
      vel.current.z += (wish.z - vel.current.z) * k;
    } else {
      vel.current.x *= Math.exp(-DRAG * dt);
      vel.current.z *= Math.exp(-DRAG * dt);
    }
    vel.current.y = 0;

    const speed = Math.hypot(vel.current.x, vel.current.z);
    if (speed > cap * 1.05) {
      const s = (cap * 1.05) / speed;
      vel.current.x *= s;
      vel.current.z *= s;
    }

    const prevX = pos.current.x;
    const prevZ = pos.current.z;
    pos.current.x += vel.current.x * dt;
    pos.current.z += vel.current.z * dt;
    pos.current.y = 0;

    flowHub.x = pos.current.x;
    flowHub.y = 0;
    flowHub.z = pos.current.z;
    flowHub.ready = true;

    if (group.current) {
      group.current.position.set(pos.current.x, 0, pos.current.z);
      const faceSpeed = Math.hypot(vel.current.x, vel.current.z);
      if (faceSpeed > FACE_EPS) {
        facing.current = Math.atan2(vel.current.x, vel.current.z);
      }
      group.current.rotation.y = facing.current;
    }

    const distanceDelta = Math.hypot(pos.current.x - prevX, pos.current.z - prevZ);

    if (distanceDelta > MOVE_EPS) {
      onMovedRef.current([pos.current.x, 0, pos.current.z], distanceDelta);
    }

    const absSpeed = Math.hypot(vel.current.x, vel.current.z);
    speedReportAccum.current += dt;
    if (
      speedReportAccum.current >= 0.15 ||
      Math.abs(absSpeed - lastReportedSpeed.current) > 0.2
    ) {
      speedReportAccum.current = 0;
      if (Math.abs(absSpeed - lastReportedSpeed.current) > 0.05) {
        lastReportedSpeed.current = absSpeed;
        setWalkSpeed(absSpeed);
      }
    }
  });

  const start = pos.current;
  return (
    <group ref={group} position={[start.x, 0, start.z]}>
      <FluidOrb
        color="#2a3a48"
        accent="#5a7080"
        size={2.2}
        opacity={0.95}
        phase={0.7}
      />
    </group>
  );
}
