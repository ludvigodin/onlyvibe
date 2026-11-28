import { OrthographicCamera } from "@react-three/drei";
import { Canvas } from "@react-three/fiber";
import { useEffect, useRef } from "react";
import * as THREE from "three";
import { useGameStore } from "../../stores/gameStore";
import { ActionObjectView } from "./ActionObject";
import { FollowCamera } from "./FollowCamera";
import { Player } from "./Player";
import { WordObject } from "./WordObject";

function Ground() {
  return (
    <mesh rotation={[-Math.PI / 2, 0, 0]} position={[0, 0, 0]} receiveShadow>
      <planeGeometry args={[400, 400]} />
      <meshStandardMaterial color="#c8d6c0" roughness={0.95} metalness={0} />
    </mesh>
  );
}

function SoftSky() {
  return (
    <>
      <color attach="background" args={["#b9cfc0"]} />
      <fog attach="fog" args={["#b9cfc0", 22, 52]} />
      <hemisphereLight args={["#e8f0e4", "#6f8a68", 0.55]} />
      <ambientLight intensity={0.35} />
      <directionalLight
        castShadow
        position={[18, 28, 12]}
        intensity={1.25}
        color="#fff4e0"
        shadow-mapSize-width={2048}
        shadow-mapSize-height={2048}
        shadow-camera-left={-20}
        shadow-camera-right={20}
        shadow-camera-top={20}
        shadow-camera-bottom={-20}
        shadow-bias={-0.0002}
      />
      <directionalLight position={[-12, 10, -8]} intensity={0.25} color="#a8c4d8" />
    </>
  );
}

function Scene() {
  const objects = useGameStore((s) => s.objects);
  const position = useGameStore((s) => s.position);
  const constants = useGameStore((s) => s.constants);
  const pendingCount = useGameStore((s) => s.pendingCount);
  const setPosition = useGameStore((s) => s.setPosition);
  const tryCollect = useGameStore((s) => s.tryCollect);
  const tryExecuteAction = useGameStore((s) => s.tryExecuteAction);
  const refreshChunks = useGameStore((s) => s.refreshChunks);
  const persistProgress = useGameStore((s) => s.persistProgress);

  const lastChunkRefresh = useRef(0);
  const lastSave = useRef(0);
  const triggered = useRef(new Set<string>());

  useEffect(() => {
    const onUnload = () => {
      void persistProgress();
    };
    window.addEventListener("beforeunload", onUnload);
    return () => window.removeEventListener("beforeunload", onUnload);
  }, [persistProgress]);

  const onMoved = (pos: [number, number, number], distanceDelta: number) => {
    setPosition(pos, distanceDelta);

    const now = performance.now();
    if (now - lastChunkRefresh.current > 800) {
      lastChunkRefresh.current = now;
      void refreshChunks();
    }
    if (now - lastSave.current > 2500) {
      lastSave.current = now;
      void persistProgress();
    }

    for (const obj of useGameStore.getState().objects) {
      const dx = obj.position[0] - pos[0];
      const dz = obj.position[2] - pos[2];
      const dist = Math.hypot(dx, dz);
      if (dist > constants.collectionRadius) {
        triggered.current.delete(obj.id);
        continue;
      }
      if (triggered.current.has(obj.id)) continue;
      triggered.current.add(obj.id);
      if (obj.type === "action") {
        if (pendingCount > 0 && obj.status === "available") {
          void tryExecuteAction(obj.id);
        }
      } else if (!obj.collected) {
        void tryCollect(obj.id);
      }
    }
  };

  return (
    <>
      <SoftSky />
      <OrthographicCamera makeDefault zoom={56} near={0.1} far={200} position={[12, 16, 12]} />
      <FollowCamera target={position} />
      <Ground />
      <Player onMoved={onMoved} />
      {objects.map((obj) =>
        obj.type === "action" ? (
          <ActionObjectView
            key={obj.id}
            object={obj}
            player={position}
            visibilityRadius={constants.visibilityRadius}
            pendingCount={pendingCount}
          />
        ) : (
          <WordObject
            key={obj.id}
            object={obj}
            player={position}
            visibilityRadius={constants.visibilityRadius}
          />
        ),
      )}
    </>
  );
}

export function World() {
  return (
    <div className="world-root">
      <Canvas shadows gl={{ antialias: true, toneMapping: THREE.ACESFilmicToneMapping }}>
        <Scene />
      </Canvas>
    </div>
  );
}
