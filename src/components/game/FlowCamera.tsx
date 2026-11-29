import { useFrame, useThree } from "@react-three/fiber";
import { useEffect, useRef } from "react";
import * as THREE from "three";
import { flowHub } from "./flowHub";
import {
  CAM_HEIGHT,
  ZOOM_DEFAULT,
  ZOOM_MAX,
  ZOOM_MIN,
} from "./wordCloudMath";

type FlowCameraProps = {
  /** Fallback before FlowMote publishes the hub. */
  target: [number, number, number];
};

/** Orthographic top-down camera locked above the org on the XZ plane. */
export function FlowCamera({ target }: FlowCameraProps) {
  const { camera, gl } = useThree();
  const lookTarget = useRef(new THREE.Vector3());

  useEffect(() => {
    const el = gl.domElement;
    el.style.cursor = "default";
    el.tabIndex = 0;

    if (camera instanceof THREE.OrthographicCamera) {
      camera.zoom = ZOOM_DEFAULT;
      camera.updateProjectionMatrix();
    }
    // -Z is screen-up so world-fixed W matches the top of the view.
    camera.up.set(0, 0, -1);

    const onWheel = (e: WheelEvent) => {
      if (!(camera instanceof THREE.OrthographicCamera)) return;
      e.preventDefault();
      const factor = e.deltaY > 0 ? 0.92 : 1.08;
      camera.zoom = THREE.MathUtils.clamp(
        camera.zoom * factor,
        ZOOM_MIN,
        ZOOM_MAX,
      );
      camera.updateProjectionMatrix();
    };

    el.addEventListener("wheel", onWheel, { passive: false });
    return () => {
      el.removeEventListener("wheel", onWheel);
    };
  }, [camera, gl]);

  useFrame(() => {
    const x = flowHub.ready ? flowHub.x : target[0];
    const z = flowHub.ready ? flowHub.z : target[2];
    camera.position.set(x, CAM_HEIGHT, z);
    lookTarget.current.set(x, 0, z);
    camera.up.set(0, 0, -1);
    camera.lookAt(lookTarget.current);
  });

  return null;
}
