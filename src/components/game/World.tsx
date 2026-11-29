import { Canvas } from "@react-three/fiber";
import { useEffect, useRef } from "react";
import * as THREE from "three";
import { useGameStore } from "../../stores/gameStore";
import { CodeProposalObjectView } from "./CodeProposalObject";
import { CouncilBubbles } from "./CouncilBubbles";
import { FlowCamera } from "./FlowCamera";
import { FlowMote } from "./FlowMote";
import { EYE_HEIGHT, wordWorldY } from "./wordCloudMath";

function SoftSky() {
  return (
    <>
      <color attach="background" args={["#b9cfc0"]} />
      <fog attach="fog" args={["#b9cfc0", 14, 28]} />
      <hemisphereLight args={["#e8f0e4", "#6f8a68", 0.7]} />
      <ambientLight intensity={0.45} />
      <directionalLight
        position={[12, 18, 8]}
        intensity={0.85}
        color="#fff4e0"
      />
      <directionalLight position={[-10, 6, -8]} intensity={0.2} color="#a8c4d8" />
    </>
  );
}

function Scene() {
  const objects = useGameStore((s) => s.objects);
  const position = useGameStore((s) => s.position);
  const constants = useGameStore((s) => s.constants);
  const generationStatus = useGameStore((s) => s.generationStatus);
  const setPosition = useGameStore((s) => s.setPosition);
  const tryApplyProposal = useGameStore((s) => s.tryApplyProposal);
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
    const radius = state.constants.interactionRadius;
    const candidates: { id: string; dist: number }[] = [];

    const eyeY = pos[1] + EYE_HEIGHT;
    for (const obj of state.objects) {
      if (obj.type !== "proposal" || obj.status !== "ready") continue;
      const dx = obj.position[0] - pos[0];
      const dz = obj.position[2] - pos[2];
      const xz = Math.hypot(dx, dz);
      // XZ-primary brush — vertical band can be taller than the eat radius.
      if (xz > radius) {
        triggered.current.delete(obj.id);
        continue;
      }
      const dy = Math.abs(wordWorldY(obj.id) - eyeY);
      if (dy > radius * 2.2) {
        triggered.current.delete(obj.id);
        continue;
      }
      if (triggered.current.has(obj.id)) continue;
      candidates.push({ id: obj.id, dist: xz });
    }

    if (candidates.length === 0) return;
    candidates.sort((a, b) => a.dist - b.dist || a.id.localeCompare(b.id));
    const chosen = candidates[0];
    triggered.current.add(chosen.id);
    void tryApplyProposal(chosen.id);
  };

  const previewRadius = constants.interactionRadius * 3;
  const showGeneratingPlaceholders = generationStatus === "generating";

  return (
    <>
      <SoftSky />
      <FlowCamera target={position} />
      <FlowMote onMoved={onMoved} />
      <CouncilBubbles />
      {objects.map((obj) => {
        if (obj.type !== "proposal") return null;
        if (
          obj.status === "queued" ||
          obj.status === "discussing" ||
          obj.status === "implementing" ||
          obj.status === "applying" ||
          obj.status === "done"
        ) {
          return null;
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
      {showGeneratingPlaceholders && (
        <FogPlaceholders center={position} radius={constants.visibilityRadius * 0.85} />
      )}
    </>
  );
}

function FogPlaceholders({
  center,
  radius,
}: {
  center: [number, number, number];
  radius: number;
}) {
  const spots = [0, 1, 2].map((i) => {
    const a = (i / 3) * Math.PI * 2 + 0.4;
    return (
      <mesh
        key={i}
        position={[
          center[0] + Math.cos(a) * radius,
          center[1] + (i - 1) * 0.8,
          center[2] + Math.sin(a) * radius,
        ]}
      >
        <sphereGeometry args={[0.12, 8, 8]} />
        <meshBasicMaterial color="#5a6b61" transparent opacity={0.25} />
      </mesh>
    );
  });
  return <>{spots}</>;
}

export function World() {
  const start = useGameStore.getState().position;
  return (
    <div className="world-root" tabIndex={0} role="application" aria-label="Walk view">
      <Canvas
        camera={{
          fov: 62,
          near: 0.1,
          far: 120,
          position: [start[0], start[1] + EYE_HEIGHT, start[2]],
        }}
        gl={{ antialias: true, toneMapping: THREE.ACESFilmicToneMapping }}
        onCreated={({ gl }) => {
          gl.domElement.tabIndex = 0;
          gl.domElement.style.outline = "none";
          // Ensure the webview receives keys as soon as the walk mounts.
          gl.domElement.focus({ preventScroll: true });
        }}
      >
        <Scene />
      </Canvas>
    </div>
  );
}
