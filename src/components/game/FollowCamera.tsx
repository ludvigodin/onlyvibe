import { useFrame, useThree } from "@react-three/fiber";
import { useRef } from "react";
import * as THREE from "three";

const OFFSET = new THREE.Vector3(12, 16, 12);

type FollowCameraProps = {
  target: [number, number, number];
};

export function FollowCamera({ target }: FollowCameraProps) {
  const { camera } = useThree();
  const look = useRef(new THREE.Vector3());

  useFrame(() => {
    const desired = new THREE.Vector3(target[0], target[1], target[2]).add(OFFSET);
    camera.position.copy(desired);
    look.current.set(target[0], target[1] + 0.8, target[2]);
    camera.lookAt(look.current);
  });

  return null;
}
