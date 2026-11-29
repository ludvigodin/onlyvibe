import { useEffect, useRef } from "react";
import { useGameStore } from "../../stores/gameStore";
import { flowHub } from "./flowHub";
import { bindFlowKeys, readFlowInput } from "./inputKeys";
import { WORLD_PX } from "./wordCloudMath";

const THRUST_BLEND = 14;
const DRAG = 3.5;
const MAX_SPEED_FACTOR = 1.15;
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

/** Org avatar on the DOM map (world-fixed WASD, XZ plane). */
export function FlowMote({ onMoved }: FlowMoteProps) {
  const el = useRef<HTMLDivElement>(null);
  const pos = useRef({
    x: useGameStore.getState().position[0],
    z: useGameStore.getState().position[2],
  });
  const vel = useRef({ x: 0, z: 0 });
  const pace = useRef(1);
  const onMovedRef = useRef(onMoved);
  const lastReportedSpeed = useRef(-1);
  const speedReportAccum = useRef(0);
  const maxSpeed = useGameStore((s) => s.constants.speed);
  const targetReady = useGameStore((s) => s.constants.targetReadyProposals ?? 10);
  const setWalkSpeed = useGameStore((s) => s.setWalkSpeed);

  onMovedRef.current = onMoved;

  useEffect(() => bindFlowKeys(), []);

  useEffect(() => {
    const unsub = useGameStore.subscribe((state, prev) => {
      if (state.sessionId !== prev.sessionId || state.screen !== prev.screen) {
        pos.current.x = state.position[0];
        pos.current.z = state.position[2];
        vel.current.x = 0;
        vel.current.z = 0;
        flowHub.x = state.position[0];
        flowHub.y = 0;
        flowHub.z = state.position[2];
        flowHub.ready = true;
      }
    });
    const p = useGameStore.getState().position;
    pos.current.x = p[0];
    pos.current.z = p[2];
    flowHub.x = p[0];
    flowHub.y = 0;
    flowHub.z = p[2];
    flowHub.ready = true;
    return unsub;
  }, []);

  useEffect(() => {
    let raf = 0;
    let last = performance.now();

    const tick = (now: number) => {
      raf = requestAnimationFrame(tick);
      const dt = Math.min((now - last) / 1000, 0.05);
      last = now;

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
      pace.current +=
        (desiredPace - pace.current) * (1 - Math.exp(-PACE_SMOOTH * dt));

      const cap =
        Math.max(3, maxSpeed || 5.5) * MAX_SPEED_FACTOR * pace.current;

      const wishX = (input.right || 0) - (input.left || 0);
      const wishZ = (input.backward || 0) - (input.forward || 0);
      const wishLen = Math.hypot(wishX, wishZ);

      if (wishLen > 1e-6) {
        const wx = (wishX / wishLen) * cap;
        const wz = (wishZ / wishLen) * cap;
        const k = 1 - Math.exp(-THRUST_BLEND * dt);
        vel.current.x += (wx - vel.current.x) * k;
        vel.current.z += (wz - vel.current.z) * k;
      } else {
        const damp = Math.exp(-DRAG * dt);
        vel.current.x *= damp;
        vel.current.z *= damp;
      }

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

      flowHub.x = pos.current.x;
      flowHub.y = 0;
      flowHub.z = pos.current.z;
      flowHub.ready = true;

      if (el.current) {
        el.current.style.left = `${pos.current.x * WORLD_PX}px`;
        el.current.style.top = `${pos.current.z * WORLD_PX}px`;
      }

      const distanceDelta = Math.hypot(
        pos.current.x - prevX,
        pos.current.z - prevZ,
      );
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
    };

    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [maxSpeed, setWalkSpeed, targetReady]);

  const start = pos.current;
  return (
    <div
      ref={el}
      className="map-orb map-orb--org"
      style={{
        left: start.x * WORLD_PX,
        top: start.z * WORLD_PX,
      }}
      aria-hidden
    />
  );
}
