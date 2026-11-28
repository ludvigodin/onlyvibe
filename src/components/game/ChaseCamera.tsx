import { useFrame, useThree } from "@react-three/fiber";
import { useEffect, useRef } from "react";
import * as THREE from "three";
import { playerMotion } from "./playerMotion";

const CHASE_DISTANCE = 6.5;
const CHASE_HEIGHT = 2.2;
const LOOK_HEIGHT = 1.35;
const PITCH_MIN = -0.35;
const PITCH_MAX = 0.55;
const HEADING_BIAS = 1.8;

type ChaseCameraProps = {
  target: [number, number, number];
};

export function ChaseCamera({ target }: ChaseCameraProps) {
  const { camera, gl } = useThree();
  const yawOffset = useRef(0);
  const pitch = useRef(0.18);
  const dragging = useRef(false);
  const lastPointer = useRef({ x: 0, y: 0 });
  const desired = useRef(new THREE.Vector3());
  const look = useRef(new THREE.Vector3());
  const smoothedYaw = useRef(0);

  useEffect(() => {
    const el = gl.domElement;

    const onPointerDown = (e: PointerEvent) => {
      if (e.button !== 0) return;
      dragging.current = true;
      lastPointer.current = { x: e.clientX, y: e.clientY };
      el.setPointerCapture(e.pointerId);
    };
    const onPointerMove = (e: PointerEvent) => {
      if (!dragging.current) return;
      const dx = e.clientX - lastPointer.current.x;
      const dy = e.clientY - lastPointer.current.y;
      lastPointer.current = { x: e.clientX, y: e.clientY };
      yawOffset.current -= dx * 0.005;
      pitch.current = Math.min(
        PITCH_MAX,
        Math.max(PITCH_MIN, pitch.current + dy * 0.004),
      );
    };
    const onPointerUp = (e: PointerEvent) => {
      dragging.current = false;
      try {
        el.releasePointerCapture(e.pointerId);
      } catch {
        /* already released */
      }
    };

    el.addEventListener("pointerdown", onPointerDown);
    el.addEventListener("pointermove", onPointerMove);
    el.addEventListener("pointerup", onPointerUp);
    el.addEventListener("pointercancel", onPointerUp);
    return () => {
      el.removeEventListener("pointerdown", onPointerDown);
      el.removeEventListener("pointermove", onPointerMove);
      el.removeEventListener("pointerup", onPointerUp);
      el.removeEventListener("pointercancel", onPointerUp);
    };
  }, [gl]);

  useFrame((_, delta) => {
    const dt = Math.min(delta, 0.05);
    const heading = playerMotion.heading;

    // Softly collapse yaw offset toward 0 so A/D turns keep the camera behind.
    if (!dragging.current) {
      const decay = 1 - Math.exp(-HEADING_BIAS * dt);
      yawOffset.current += (0 - yawOffset.current) * decay * 0.35;
    }

    const chaseYaw = heading + Math.PI + yawOffset.current;
    smoothedYaw.current +=
      ((chaseYaw - smoothedYaw.current + Math.PI * 3) % (Math.PI * 2) - Math.PI) *
      (1 - Math.exp(-dt * 8));

    const yaw = smoothedYaw.current;
    const cosP = Math.cos(pitch.current);
    const sinP = Math.sin(pitch.current);
    const dist = CHASE_DISTANCE * cosP;
    const height = CHASE_HEIGHT + CHASE_DISTANCE * sinP;

    desired.current.set(
      target[0] + Math.sin(yaw) * dist,
      target[1] + height,
      target[2] + Math.cos(yaw) * dist,
    );

    camera.position.lerp(desired.current, 1 - Math.exp(-dt * 10));
    look.current.set(target[0], target[1] + LOOK_HEIGHT, target[2]);
    camera.lookAt(look.current);
  });

  return null;
}
