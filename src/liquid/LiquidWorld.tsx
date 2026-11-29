import { useEffect, useRef, useState } from "react";
import { flowHub } from "../components/game/flowHub";
import { bindFlowKeys, readFlowInput } from "../components/game/inputKeys";
import { mapZoom } from "../components/game/mapZoom";
import {
  ZOOM_DEFAULT,
  ZOOM_MAX,
  ZOOM_MIN,
} from "../components/game/wordCloudMath";
import { useGameStore } from "../stores/gameStore";
import type { CodeProposalObject } from "../types/game";
import { NearbyList } from "./a11y/NearbyList";
import { CouncilBubblesScreen } from "./CouncilBubblesScreen";
import type { PointerTravelState } from "./input/pointer";
import { attachPointerTravel, mergeWish } from "./input/pointer";
import { createLiquidRenderer } from "./render/renderer";
import { DEFAULT_MOTION } from "./sim/config";
import type { LiquidBlob } from "./sim/types";
import { LiquidWorldSim } from "./sim/world";
import {
  getActiveStyle,
  getStyleId,
  setStyle,
  subscribeStyle,
} from "./styleStore";
import { STYLE_IDS, STYLE_PRESETS, type StyleId } from "./styles/presets";
import { LabelsOverlay } from "./text/LabelsOverlay";

function prefersReducedMotion(): boolean {
  return (
    typeof window !== "undefined" &&
    window.matchMedia?.("(prefers-reduced-motion: reduce)")?.matches === true
  );
}

export function LiquidWorld() {
  const rootRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const simRef = useRef<LiquidWorldSim | null>(null);
  const pointerRef = useRef<PointerTravelState>({
    wishScreen: { x: 0, y: 0 },
    active: false,
  });
  const simPausedRef = useRef(false);
  const hooksRef = useRef({
    setPosition: useGameStore.getState().setPosition,
    tryApplyProposal: useGameStore.getState().tryApplyProposal,
    refreshChunks: useGameStore.getState().refreshChunks,
    persistProgress: useGameStore.getState().persistProgress,
    setWalkSpeed: useGameStore.getState().setWalkSpeed,
  });

  const [unsupported, setUnsupported] = useState(false);
  const [labelState, setLabelState] = useState<{
    blobs: LiquidBlob[];
    camera: LiquidWorldSim["camera"] | null;
    playerPos: { x: number; y: number };
  }>({ blobs: [], camera: null, playerPos: { x: 0, y: 0 } });
  const [nearby, setNearby] = useState<LiquidBlob[]>([]);
  const [inspectId, setInspectId] = useState<string | null>(null);
  const [nearbyOpen, setNearbyOpen] = useState(false);
  const [styleId, setStyleIdState] = useState<StyleId>(() => getStyleId());
  const [simPaused, setSimPaused] = useState(false);

  const interactionRadius = useGameStore((s) => s.constants.interactionRadius);
  const tryApplyProposal = useGameStore((s) => s.tryApplyProposal);
  const persistProgress = useGameStore((s) => s.persistProgress);
  const refreshChunks = useGameStore((s) => s.refreshChunks);
  const setPosition = useGameStore((s) => s.setPosition);
  const setWalkSpeed = useGameStore((s) => s.setWalkSpeed);

  hooksRef.current = {
    setPosition,
    tryApplyProposal,
    refreshChunks,
    persistProgress,
    setWalkSpeed,
  };
  simPausedRef.current = simPaused;

  const lastChunkRefresh = useRef(0);
  const lastSave = useRef(0);
  const triggered = useRef(new Set<string>());
  const labelAccum = useRef(0);

  useEffect(() => bindFlowKeys(), []);
  useEffect(() => subscribeStyle(() => setStyleIdState(getStyleId())), []);

  useEffect(() => {
    const onUnload = () => {
      void hooksRef.current.persistProgress();
    };
    window.addEventListener("beforeunload", onUnload);
    return () => window.removeEventListener("beforeunload", onUnload);
  }, []);

  useEffect(() => {
    void refreshChunks();
    const id = window.setInterval(() => {
      const status = useGameStore.getState().generationStatus;
      if (
        status === "generating" ||
        status === "needs_openai_key" ||
        status === "needs_opencode" ||
        status?.startsWith("error:")
      ) {
        void hooksRef.current.refreshChunks();
      }
    }, 1200);
    return () => window.clearInterval(id);
  }, [refreshChunks]);

  useEffect(() => {
    mapZoom.value = ZOOM_DEFAULT;
    const canvas = canvasRef.current;
    const root = rootRef.current;
    if (!canvas || !root) return;

    const renderer = createLiquidRenderer(canvas);
    if (!renderer) {
      setUnsupported(true);
      return;
    }

    const rect = root.getBoundingClientRect();
    const start = useGameStore.getState().position;
    const sim = new LiquidWorldSim(
      rect.width,
      rect.height,
      { x: start[0], y: start[2] },
      {
        onMoved: (pos, distanceDelta) => {
          hooksRef.current.setPosition([pos[0], 0, pos[2]], distanceDelta);
          flowHub.x = pos[0];
          flowHub.y = 0;
          flowHub.z = pos[2];
          flowHub.ready = true;

          const now = performance.now();
          if (now - lastChunkRefresh.current > 800) {
            lastChunkRefresh.current = now;
            void hooksRef.current.refreshChunks();
          }
          if (now - lastSave.current > 2500) {
            lastSave.current = now;
            void hooksRef.current.persistProgress();
          }
        },
        onCollect: (objectId) => {
          if (triggered.current.has(objectId)) return;
          triggered.current.add(objectId);
          void hooksRef.current.tryApplyProposal(objectId);
        },
        onWalkSpeed: (speed) => hooksRef.current.setWalkSpeed(speed),
      },
    );
    simRef.current = sim;
    sim.setZoom(mapZoom.value);

    flowHub.x = start[0];
    flowHub.y = 0;
    flowHub.z = start[2];
    flowHub.ready = true;

    const fieldScale = DEFAULT_MOTION.fieldInternalScale;
    const resize = () => {
      const r = root.getBoundingClientRect();
      const d = Math.min(window.devicePixelRatio || 1, 2);
      renderer.resize(r.width, r.height, d * fieldScale);
      sim.resize(r.width, r.height);
    };
    resize();

    const ro = new ResizeObserver(() => resize());
    ro.observe(root);

    const unPointer = attachPointerTravel(canvas, {
      deadZoneCss: DEFAULT_MOTION.deadZoneCss,
      getCenter: () => {
        const r = root.getBoundingClientRect();
        return { x: r.left + r.width * 0.5, y: r.top + r.height * 0.5 };
      },
      state: pointerRef.current,
    });

    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      const factor = e.deltaY > 0 ? 0.94 : 1.06;
      mapZoom.value = Math.min(
        ZOOM_MAX,
        Math.max(ZOOM_MIN, mapZoom.value * factor),
      );
      sim.setZoom(mapZoom.value);
    };
    root.addEventListener("wheel", onWheel, { passive: false });
    root.focus({ preventScroll: true });

    const onKey = (e: KeyboardEvent) => {
      if (e.target instanceof HTMLElement) {
        const tag = e.target.tagName;
        if (
          tag === "INPUT" ||
          tag === "TEXTAREA" ||
          tag === "SELECT" ||
          e.target.isContentEditable
        ) {
          return;
        }
      }
      if (e.code === "Escape") {
        sim.cancelAbsorption();
        setInspectId(null);
      }
      if (e.code === "Space" && !e.repeat) {
        e.preventDefault();
        setSimPaused((p) => !p);
      }
      if (e.code === "KeyN" && (e.metaKey || e.ctrlKey)) {
        e.preventDefault();
        setNearbyOpen((v) => !v);
      }
    };
    window.addEventListener("keydown", onKey, true);

    const unsubStore = useGameStore.subscribe((state, prev) => {
      if (state.sessionId !== prev.sessionId || state.screen !== prev.screen) {
        sim.resetPosition({
          x: state.position[0],
          y: state.position[2],
        });
        triggered.current.clear();
        flowHub.x = state.position[0];
        flowHub.y = 0;
        flowHub.z = state.position[2];
        flowHub.ready = true;
      }
    });

    let raf = 0;
    let last = performance.now();

    const tick = (now: number) => {
      raf = requestAnimationFrame(tick);
      const dt = Math.min((now - last) / 1000, 0.05);
      last = now;

      const state = useGameStore.getState();
      const proposals = state.objects.filter(
        (o): o is CodeProposalObject => o.type === "proposal",
      );

      sim.sync({
        proposals,
        visibilityRadius: state.constants.visibilityRadius,
        interactionRadius: state.constants.interactionRadius,
        speed: state.constants.speed,
        targetReady: state.constants.targetReadyProposals ?? 10,
        generationStatus: state.generationStatus,
        mutating: state.mutating,
        reducedMotion: prefersReducedMotion(),
        paused: simPausedRef.current || state.codingPaused,
      });

      const input = readFlowInput();
      const keyWish = {
        x: (input.right || 0) - (input.left || 0),
        y: (input.backward || 0) - (input.forward || 0),
      };
      const keyLen = Math.hypot(keyWish.x, keyWish.y);
      if (keyLen > 1) {
        keyWish.x /= keyLen;
        keyWish.y /= keyLen;
      }
      const ptr = pointerRef.current;
      const wish = mergeWish(keyWish, ptr.wishScreen, ptr.active);
      sim.setWishVelocity(wish);
      sim.setZoom(mapZoom.value);
      sim.step(dt);

      for (const id of [...triggered.current]) {
        const obj = state.objects.find((o) => o.id === id);
        if (
          !obj ||
          (obj.type === "proposal" &&
            (obj.status === "failed" ||
              obj.status === "done" ||
              obj.status === "stale"))
        ) {
          triggered.current.delete(id);
        }
      }

      const style = getActiveStyle(now);
      const blobs = sim.getRenderBlobs(DEFAULT_MOTION.maxVisibleBlobs);
      renderer.draw(
        blobs,
        sim.camera,
        style,
        sim.time,
        DEFAULT_MOTION,
        prefersReducedMotion(),
      );

      labelAccum.current += dt;
      if (labelAccum.current >= 1 / 30) {
        labelAccum.current = 0;
        setLabelState({
          blobs: [sim.player, ...sim.entities],
          camera: {
            center: { ...sim.camera.center },
            viewport: { ...sim.camera.viewport },
            zoom: sim.camera.zoom,
          },
          playerPos: { ...sim.player.position },
        });
        setNearby(sim.nearbyProposals(10));
      }
    };
    raf = requestAnimationFrame(tick);

    return () => {
      cancelAnimationFrame(raf);
      ro.disconnect();
      unPointer();
      root.removeEventListener("wheel", onWheel);
      window.removeEventListener("keydown", onKey, true);
      unsubStore();
      renderer.dispose();
      simRef.current = null;
    };
  }, []);

  return (
    <div
      ref={rootRef}
      className="world-root liquid-world"
      role="application"
      aria-label="Liquid map view"
    >
      {unsupported ? (
        <div className="liquid-unsupported" role="alert">
          <p>WebGL2 is required for the liquid map.</p>
          <p>Update your GPU drivers or use a WebGL2-capable WebView.</p>
        </div>
      ) : (
        <canvas ref={canvasRef} className="liquid-canvas" />
      )}

      {!unsupported && labelState.camera && (
        <LabelsOverlay
          blobs={labelState.blobs}
          camera={labelState.camera}
          worldPx={DEFAULT_MOTION.worldPx}
          playerPos={labelState.playerPos}
          inspectId={inspectId}
          interactionRadius={interactionRadius}
        />
      )}

      <CouncilBubblesScreen />

      <div className="liquid-chrome">
        <NearbyList
          items={nearby}
          selectedId={inspectId}
          onSelect={setInspectId}
          onConfirm={(id) => {
            const ent = nearby.find((e) => e.id === id);
            if (ent?.objectId) {
              void tryApplyProposal(ent.objectId);
            }
          }}
          open={nearbyOpen}
          onToggle={() => setNearbyOpen((v) => !v)}
        />
        <label className="liquid-style-picker">
          <span className="liquid-style-label">Style</span>
          <select
            value={styleId}
            onChange={(e) => setStyle(e.target.value as StyleId)}
            aria-label="Liquid material style"
          >
            {STYLE_IDS.map((id) => (
              <option key={id} value={id}>
                {STYLE_PRESETS[id].label}
              </option>
            ))}
          </select>
        </label>
        {simPaused && (
          <div className="liquid-paused-badge" aria-live="polite">
            Paused (Space)
          </div>
        )}
      </div>
    </div>
  );
}
