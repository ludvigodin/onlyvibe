import { useFrame } from "@react-three/fiber";
import { useEffect, useRef } from "react";
import * as THREE from "three";
import { useGameStore } from "../../stores/gameStore";
import { flowHub } from "./flowHub";
import { flowLook } from "./flowLook";
import { bindFlowKeys, readFlowInput } from "./inputKeys";
import { EYE_HEIGHT, wordWorldY } from "./wordCloudMath";

const THRUST_BLEND = 14;
const DRAG = 3.5;
const MAX_SPEED_FACTOR = 1.15;
const AIM_MAGNET = 3.5;
const CENTER_ASSIST = 3.8;
const AIM_CONE = 0.35;
const MIN_PACE = 0.6;
const PACE_SMOOTH = 3.2;
const MOVE_EPS = 1e-4;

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

export function FlowMote({ onMoved }: FlowMoteProps) {
  const mote = useRef<THREE.Mesh>(null);
  const pos = useRef(new THREE.Vector3(...useGameStore.getState().position));
  const vel = useRef(new THREE.Vector3());
  const pace = useRef(1);
  const onMovedRef = useRef(onMoved);
  const lastReportedSpeed = useRef(-1);
  const speedReportAccum = useRef(0);
  const maxSpeed = useGameStore((s) => s.constants.speed);
  const targetReady = useGameStore((s) => s.constants.targetReadyProposals ?? 10);
  const visibilityRadius = useGameStore((s) => s.constants.visibilityRadius);
  const setWalkSpeed = useGameStore((s) => s.setWalkSpeed);

  onMovedRef.current = onMoved;

  useEffect(() => bindFlowKeys(), []);

  // Keep local pose aligned if the walk is (re)loaded.
  useEffect(() => {
    const unsub = useGameStore.subscribe((state, prev) => {
      if (state.sessionId !== prev.sessionId || state.screen !== prev.screen) {
        pos.current.set(state.position[0], state.position[1], state.position[2]);
        vel.current.set(0, 0, 0);
        flowHub.x = state.position[0];
        flowHub.y = state.position[1];
        flowHub.z = state.position[2];
        flowHub.ready = true;
      }
    });
    const p = useGameStore.getState().position;
    pos.current.set(p[0], p[1], p[2]);
    flowHub.x = p[0];
    flowHub.y = p[1];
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

    const yaw = flowLook.yaw;
    const pitch = flowLook.pitch;
    const cosP = Math.cos(pitch);
    const forward = new THREE.Vector3(
      Math.sin(yaw) * cosP,
      Math.sin(pitch),
      Math.cos(yaw) * cosP,
    );
    const right = new THREE.Vector3(Math.cos(yaw), 0, -Math.sin(yaw));
    const up = new THREE.Vector3(0, 1, 0);

    const wish = new THREE.Vector3();
    if (input.forward) wish.addScaledVector(forward, input.forward);
    if (input.backward) wish.addScaledVector(forward, -input.backward);
    if (input.right) wish.addScaledVector(right, input.right);
    if (input.left) wish.addScaledVector(right, -input.left);
    if (input.up) wish.addScaledVector(up, input.up);
    if (input.down) wish.addScaledVector(up, -input.down);

    if (wish.lengthSq() > 1e-6) {
      wish.normalize().multiplyScalar(cap);
      // Direct thrust toward wish velocity — WASD should feel immediate.
      const k = 1 - Math.exp(-THRUST_BLEND * dt);
      vel.current.x += (wish.x - vel.current.x) * k;
      vel.current.y += (wish.y - vel.current.y) * k;
      vel.current.z += (wish.z - vel.current.z) * k;
    } else {
      vel.current.multiplyScalar(Math.exp(-DRAG * dt));
    }

    // Soft aim assist only while thrusting forward — never blocks free WASD.
    if (input.forward > 0) {
      let aimed: {
        dx: number;
        dy: number;
        dz: number;
        dist: number;
        align: number;
      } | null = null;
      const eyeY = pos.current.y + EYE_HEIGHT;
      for (const obj of state.objects) {
        if (obj.type !== "proposal" || obj.status !== "ready") continue;
        const dx = obj.position[0] - pos.current.x;
        const dy = wordWorldY(obj.id) - eyeY;
        const dz = obj.position[2] - pos.current.z;
        const dist = Math.hypot(dx, dy, dz);
        if (dist < 0.05 || dist > visibilityRadius) continue;
        const align = (dx * forward.x + dy * forward.y + dz * forward.z) / dist;
        if (align < AIM_CONE) continue;
        const score = dist / (0.35 + align);
        if (!aimed || score < aimed.dist / (0.35 + aimed.align)) {
          aimed = { dx, dy, dz, dist, align };
        }
      }

      if (aimed) {
        const inv = 1 / aimed.dist;
        const magnet = aimed.align * AIM_MAGNET * pace.current * dt;
        vel.current.x += aimed.dx * inv * magnet;
        vel.current.z += aimed.dz * inv * magnet;

        const along = aimed.dx * forward.x + aimed.dz * forward.z;
        const latX = aimed.dx - forward.x * along;
        const latZ = aimed.dz - forward.z * along;
        const latLen = Math.hypot(latX, latZ);
        if (latLen > 0.08) {
          const assist =
            CENTER_ASSIST * pace.current * aimed.align * (1 - Math.min(1, latLen / 8)) * dt;
          vel.current.x += (latX / latLen) * assist;
          vel.current.z += (latZ / latLen) * assist;
        }
      }
    }

    const speed = vel.current.length();
    if (speed > cap * 1.05) vel.current.multiplyScalar((cap * 1.05) / speed);

    const prevX = pos.current.x;
    const prevY = pos.current.y;
    const prevZ = pos.current.z;
    pos.current.addScaledVector(vel.current, dt);

    flowHub.x = pos.current.x;
    flowHub.y = pos.current.y;
    flowHub.z = pos.current.z;
    flowHub.ready = true;

    if (mote.current) {
      mote.current.position.copy(pos.current);
    }

    const distanceDelta = Math.hypot(
      pos.current.x - prevX,
      pos.current.y - prevY,
      pos.current.z - prevZ,
    );

    // Avoid thrashing React/Zustand every frame while standing still.
    if (distanceDelta > MOVE_EPS) {
      onMovedRef.current(
        [pos.current.x, pos.current.y, pos.current.z],
        distanceDelta,
      );
    }

    const absSpeed = vel.current.length();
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

  return (
    <mesh ref={mote} visible={false} position={pos.current.toArray() as [number, number, number]}>
      <sphereGeometry args={[0.05, 8, 8]} />
      <meshBasicMaterial color="#2f6f4e" />
    </mesh>
  );
}
