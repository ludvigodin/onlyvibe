import { useEffect, useRef, useState } from "react";
import { flowHub } from "../components/game/flowHub";
import { bindFlowKeys, readFlowInput } from "../components/game/inputKeys";
import { mapZoom } from "../components/game/mapZoom";
import {
  fitWalkZoom,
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
  }>({ blobs: [], camera: null });
  const [nearby, setNearby] = useState<LiquidBlob[]>([]);
  const [inspectId, setInspectId] = useState<string | null>(null);
  const [nearbyOpen, setNearbyOpen] = useState(false);
  const [styleId, setStyleIdState] = useState<StyleId>(() => getStyleId());
  const [simPaused, setSimPaused] = useState(false);

  const codingPaused = useGameStore((s) => s.codingPaused);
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
      const state = useGameStore.getState();
      const status = state.generationStatus;
      const [x, , z] = state.position;
      const readyNearby = state.objects.filter(
        (object) =>
          object.type === "proposal" &&
          object.status === "ready" &&
          Math.hypot(object.position[0] - x, object.position[2] - z) <=
            state.constants.generationRadius,
      ).length;
      const refill =
        !state.mutating &&
        !state.codingPaused &&
        (status === "ready" || status == null) &&
        readyNearby < state.constants.targetReadyProposals;
      if (
        refill ||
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
          const { sessionId } = useGameStore.getState();
          void hooksRef.current.tryApplyProposal(objectId).then((queued) => {
            if (
              !queued &&
              useGameStore.getState().sessionId === sessionId &&
              simRef.current === sim
            ) {
              triggered.current.delete(objectId);
              sim.restoreUnqueuedProposal(objectId);
            }
          });
        },
        onWalkSpeed: (speed) => hooksRef.current.setWalkSpeed(speed),
      },
    );
    simRef.current = sim;
    flowHub.x = start[0];
    flowHub.y = 0;
    flowHub.z = start[2];
    flowHub.ready = true;

    const fieldScale = DEFAULT_MOTION.fieldInternalScale;
    let manualZoom = false;
    const resize = () => {
      const r = root.getBoundingClientRect();
      const d = Math.min(window.devicePixelRatio || 1, 2);
      renderer.resize(r.width, r.height, Math.max(1, d * fieldScale));
      sim.resize(r.width, r.height);
      if (!manualZoom) {
        mapZoom.value = fitWalkZoom(r.width, r.height);
        sim.setZoom(mapZoom.value);
      }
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
      manualZoom = true;
      const factor = e.deltaY > 0 ? 0.94 : 1.06;
      mapZoom.value = Math.min(
        ZOOM_MAX,
        Math.max(ZOOM_MIN, mapZoom.value * factor),
      );
      sim.setZoom(mapZoom.value);
    };
    canvas.addEventListener("wheel", onWheel, { passive: false });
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
      if (
        e.code === "Space" &&
        !e.repeat &&
        !(e.target instanceof HTMLButtonElement)
      ) {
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

    const motionPreference = window.matchMedia(
      "(prefers-reduced-motion: reduce)",
    );
    let raf = 0;
    let last = performance.now();
    let lastNearbyUpdate = -Infinity;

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
        reducedMotion: motionPreference.matches,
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
      const blobs = sim.getVisibleBlobs(DEFAULT_MOTION.maxVisibleBlobs);
      renderer.draw(
        blobs,
        sim.camera,
        style,
        sim.time,
        DEFAULT_MOTION,
        motionPreference.matches,
      );

      setLabelState({
        blobs,
        camera: {
          center: { ...sim.camera.center },
          viewport: { ...sim.camera.viewport },
          zoom: sim.camera.zoom,
        },
      });
      if (now - lastNearbyUpdate >= 120) {
        lastNearbyUpdate = now;
        setNearby(sim.nearbyProposals(10));
      }
    };
    raf = requestAnimationFrame(tick);

    return () => {
      cancelAnimationFrame(raf);
      ro.disconnect();
      unPointer();
      canvas.removeEventListener("wheel", onWheel);
      window.removeEventListener("keydown", onKey, true);
      unsubStore();
      simRef.current = null;
      renderer.dispose();
    };
  }, []);

  return (
    <div
      ref={rootRef}
      className="world-root liquid-world"
      role="application"
      aria-label="Liquid map view"
      tabIndex={-1}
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
          inspectId={inspectId}
        />
      )}

      <CouncilBubblesScreen />

      <div className="liquid-chrome">
        <NearbyList
          items={nearby}
          selectedId={inspectId}
          onSelect={setInspectId}
          canSwallow={
            !simPaused &&
            !codingPaused &&
            !nearby.some((blob) => blob.phase.kind === "absorbing")
          }
          onConfirm={(id) => {
            if (
              !simPausedRef.current &&
              !useGameStore.getState().codingPaused
            ) {
              simRef.current?.swallowProposal(id);
            }
          }}
          open={nearbyOpen}
          onToggle={() => setNearbyOpen((v) => !v)}
        />
        <label className="liquid-style-picker">
          <span>Material</span>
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
