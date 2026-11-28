import { Canvas } from "@react-three/fiber";
import { useEffect, useRef } from "react";
import * as THREE from "three";
import { useGameStore } from "../../stores/gameStore";
import { ActionObjectView } from "./ActionObject";
import { ChaseCamera } from "./ChaseCamera";
import { CodeProposalObjectView } from "./CodeProposalObject";
import { Player } from "./Player";
import { ProjectBillboard } from "./ProjectBillboard";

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
      <fog attach="fog" args={["#b9cfc0", 30, 80]} />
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
  const tryApplyProposal = useGameStore((s) => s.tryApplyProposal);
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

  // Kick an immediate chunk refresh on enter, then poll while generation is still settling
  // so proposal labels appear without requiring the player to walk first.
  useEffect(() => {
    void refreshChunks();
    const id = window.setInterval(() => {
      const status = useGameStore.getState().generationStatus;
      if (
        status === "generating" ||
        status === "needs_openai_key" ||
        status === "needs_opencode" ||
        (status != null && status.startsWith("error:"))
      ) {
        void refreshChunks();
      }
    }, 1200);
    return () => window.clearInterval(id);
  }, [refreshChunks]);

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

    const state = useGameStore.getState();
    if (state.mutating) return;

    const radius = state.constants.interactionRadius;
    const candidates: { id: string; dist: number; kind: "action" | "proposal" }[] =
      [];

    for (const obj of state.objects) {
      const dx = obj.position[0] - pos[0];
      const dz = obj.position[2] - pos[2];
      const dist = Math.hypot(dx, dz);
      if (dist > radius) {
        triggered.current.delete(obj.id);
        continue;
      }
      if (triggered.current.has(obj.id)) continue;

      if (obj.type === "action") {
        if (state.pendingCount > 0 && obj.status === "available") {
          candidates.push({ id: obj.id, dist, kind: "action" });
        }
      } else if (obj.type === "proposal") {
        if (obj.status === "ready") {
          candidates.push({ id: obj.id, dist, kind: "proposal" });
        }
      }
    }

    if (candidates.length === 0) return;
    candidates.sort((a, b) => a.dist - b.dist || a.id.localeCompare(b.id));
    const chosen = candidates[0];
    triggered.current.add(chosen.id);
    if (chosen.kind === "action") {
      void tryExecuteAction(chosen.id);
    } else {
      void tryApplyProposal(chosen.id);
    }
  };

  const previewRadius = constants.interactionRadius * 3;

  return (
    <>
      <SoftSky />
      <ChaseCamera target={position} />
      <Ground />
      <Player onMoved={onMoved} />
      <ProjectBillboard />
      {objects.map((obj) => {
        if (obj.type === "action") {
          return (
            <ActionObjectView
              key={obj.id}
              object={obj}
              player={position}
              visibilityRadius={constants.visibilityRadius}
              pendingCount={pendingCount}
            />
          );
        }
        const dx = obj.position[0] - position[0];
        const dz = obj.position[2] - position[2];
        const dist = Math.hypot(dx, dz);
        return (
          <CodeProposalObjectView
            key={obj.id}
            object={obj}
            player={position}
            visibilityRadius={constants.visibilityRadius}
            showPreview={dist <= previewRadius && dist > constants.interactionRadius}
          />
        );
      })}
    </>
  );
}

export function World() {
  return (
    <div className="world-root">
      <Canvas
        shadows
        camera={{ fov: 55, near: 0.1, far: 200, position: [0, 4, 8] }}
        gl={{ antialias: true, toneMapping: THREE.ACESFilmicToneMapping }}
      >
        <Scene />
      </Canvas>
    </div>
  );
}
