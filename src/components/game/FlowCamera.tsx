import { useFrame, useThree } from "@react-three/fiber";
import { useEffect, useRef } from "react";
import * as THREE from "three";
import { flowHub } from "./flowHub";
import { flowLook } from "./flowLook";
import { readFlowLookDelta } from "./inputKeys";
import { EYE_HEIGHT } from "./wordCloudMath";

const PITCH_MIN = -1.05;
const PITCH_MAX = 1.05;

type FlowCameraProps = {
  /** Fallback before FlowMote publishes the hub. */
  target: [number, number, number];
};

/** Hub camera: eye-height snap to the mote so the word ring sits around the crosshair. */
export function FlowCamera({ target }: FlowCameraProps) {
  const { camera, gl } = useThree();
  const yaw = useRef(0);
  const pitch = useRef(0);
  const dragging = useRef(false);
  const lastPointer = useRef({ x: 0, y: 0 });
  const lookTarget = useRef(new THREE.Vector3());

  useEffect(() => {
    const el = gl.domElement;
    el.style.cursor = "grab";
    el.tabIndex = 0;

    const onPointerDown = (e: PointerEvent) => {
      if (e.button !== 0) return;
      dragging.current = true;
      lastPointer.current = { x: e.clientX, y: e.clientY };
      el.style.cursor = "grabbing";
      el.focus({ preventScroll: true });
      el.setPointerCapture(e.pointerId);
    };
    const onPointerMove = (e: PointerEvent) => {
      if (!dragging.current) return;
      const dx = e.clientX - lastPointer.current.x;
      const dy = e.clientY - lastPointer.current.y;
      lastPointer.current = { x: e.clientX, y: e.clientY };
      yaw.current -= dx * 0.0045;
      pitch.current = Math.min(
        PITCH_MAX,
        Math.max(PITCH_MIN, pitch.current - dy * 0.0035),
      );
    };
    const onPointerUp = (e: PointerEvent) => {
      dragging.current = false;
      el.style.cursor = "grab";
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
    const look = readFlowLookDelta(dt);
    if (look.yaw !== 0 || look.pitch !== 0) {
      yaw.current += look.yaw;
      pitch.current = Math.min(
        PITCH_MAX,
        Math.max(PITCH_MIN, pitch.current + look.pitch),
      );
    }

    flowLook.yaw = yaw.current;
    flowLook.pitch = pitch.current;

    const x = flowHub.ready ? flowHub.x : target[0];
    const y = (flowHub.ready ? flowHub.y : target[1]) + EYE_HEIGHT;
    const z = flowHub.ready ? flowHub.z : target[2];
    camera.position.set(x, y, z);

    const cy = Math.cos(pitch.current);
    lookTarget.current.set(
      x + Math.sin(yaw.current) * cy,
      y + Math.sin(pitch.current),
      z + Math.cos(yaw.current) * cy,
    );
    camera.lookAt(lookTarget.current);
  });

  return null;
}
