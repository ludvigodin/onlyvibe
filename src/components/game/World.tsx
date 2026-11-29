import { Canvas } from "@react-three/fiber";
import { useEffect, useRef } from "react";
import * as THREE from "three";
import { useGameStore } from "../../stores/gameStore";
import { CodeProposalObjectView } from "./CodeProposalObject";
import { CouncilBubbles } from "./CouncilBubbles";
import { FlowCamera } from "./FlowCamera";
import { FlowMote } from "./FlowMote";
import { FluidOrb } from "./FluidOrb";
import { CAM_HEIGHT, MARKER_Y, ZOOM_DEFAULT } from "./wordCloudMath";

function MapAtmosphere() {
  return (
    <>
      <color attach="background" args={["#ffffff"]} />
      <ambientLight intensity={1} />
      <mesh rotation={[-Math.PI / 2, 0, 0]} position={[0, -0.05, 0]}>
        <planeGeometry args={[500, 500]} />
        <meshBasicMaterial color="#ffffff" />
      </mesh>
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
    setPosition([pos[0], 0, pos[2]], distanceDelta);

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
    // Wider than the stored brush so collect matches orbs that have slid toward you.
    const radius = Math.max(state.constants.interactionRadius, 2.6);
    const candidates: { id: string; dist: number }[] = [];

    for (const obj of state.objects) {
      if (obj.type !== "proposal" || obj.status !== "ready") continue;
      const dx = obj.position[0] - pos[0];
      const dz = obj.position[2] - pos[2];
      const xz = Math.hypot(dx, dz);
      if (xz > radius) {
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
      <MapAtmosphere />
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
      <group
        key={i}
        position={[
          center[0] + Math.cos(a) * radius,
          MARKER_Y,
          center[2] + Math.sin(a) * radius,
        ]}
      >
        <FluidOrb
          color="#6a7580"
          accent="#9aa3ab"
          size={1.6}
          opacity={0.65}
          phase={i * 1.7}
        />
      </group>
    );
  });
  return <>{spots}</>;
}

export function World() {
  const start = useGameStore.getState().position;
  return (
    <div className="world-root" tabIndex={0} role="application" aria-label="Map view">
      <Canvas
        orthographic
        camera={{
          zoom: ZOOM_DEFAULT,
          near: 0.1,
          far: 200,
          position: [start[0], CAM_HEIGHT, start[2]],
          up: [0, 0, -1],
        }}
        gl={{ antialias: true, toneMapping: THREE.ACESFilmicToneMapping }}
        onCreated={({ gl, camera }) => {
          gl.domElement.tabIndex = 0;
          gl.domElement.style.outline = "none";
          camera.up.set(0, 0, -1);
          camera.lookAt(start[0], 0, start[2]);
          gl.domElement.focus({ preventScroll: true });
        }}
      >
        <Scene />
      </Canvas>
    </div>
  );
}
