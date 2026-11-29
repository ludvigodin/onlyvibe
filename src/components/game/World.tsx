import { useEffect, useRef } from "react";
import { useGameStore } from "../../stores/gameStore";
import { CodeProposalObjectView } from "./CodeProposalObject";
import { CouncilBubbles } from "./CouncilBubbles";
import { FlowMote } from "./FlowMote";
import { flowHub } from "./flowHub";
import { mapZoom } from "./mapZoom";
import {
  WORLD_PX,
  ZOOM_DEFAULT,
  ZOOM_MAX,
  ZOOM_MIN,
} from "./wordCloudMath";

function FogPlaceholders({
  center,
  radius,
}: {
  center: [number, number, number];
  radius: number;
}) {
  return (
    <>
      {[0, 1, 2].map((i) => {
        const a = (i / 3) * Math.PI * 2 + 0.4;
        const x = center[0] + Math.cos(a) * radius;
        const z = center[2] + Math.sin(a) * radius;
        return (
          <div
            key={i}
            className="map-orb map-orb--fog"
            style={{
              left: x * WORLD_PX,
              top: z * WORLD_PX,
              animationDelay: `${i * -0.8}s`,
            }}
            aria-hidden
          />
        );
      })}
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
            showPreview={
              dist <= previewRadius && dist > constants.interactionRadius
            }
          />
        );
      })}
      {showGeneratingPlaceholders && (
        <FogPlaceholders
          center={position}
          radius={constants.visibilityRadius * 0.85}
        />
      )}
    </>
  );
}

export function World() {
  const rootRef = useRef<HTMLDivElement>(null);
  const mapRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    mapZoom.value = ZOOM_DEFAULT;
  }, []);

  useEffect(() => {
    const root = rootRef.current;
    if (!root) return;

    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      const factor = e.deltaY > 0 ? 0.94 : 1.06;
      mapZoom.value = Math.min(
        ZOOM_MAX,
        Math.max(ZOOM_MIN, mapZoom.value * factor),
      );
    };

    root.addEventListener("wheel", onWheel, { passive: false });
    root.focus({ preventScroll: true });
    return () => root.removeEventListener("wheel", onWheel);
  }, []);

  useEffect(() => {
    let raf = 0;
    const tick = () => {
      raf = requestAnimationFrame(tick);
      const map = mapRef.current;
      if (!map) return;
      const x = flowHub.ready
        ? flowHub.x
        : useGameStore.getState().position[0];
      const z = flowHub.ready
        ? flowHub.z
        : useGameStore.getState().position[2];
      const zoom = mapZoom.value;
      map.style.transform = `translate(50vw, 50vh) scale(${zoom}) translate(${-x * WORLD_PX}px, ${-z * WORLD_PX}px)`;
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, []);

  return (
    <div
      ref={rootRef}
      className="world-root"
      tabIndex={0}
      role="application"
      aria-label="Map view"
    >
      <div ref={mapRef} className="world-map">
        <Scene />
      </div>
    </div>
  );
}
