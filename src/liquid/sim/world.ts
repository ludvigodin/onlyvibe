import { proposalStatusVisual } from "../../components/game/proposalStatusVisual";
import type { CodeProposalObject } from "../../types/game";
import { measureProposalAxes } from "../text/layout";
import { type Camera, createCamera, type Vec2 } from "./camera";
import {
  ATTRACTION_ACCEL_WORLD,
  ATTRACTION_RANGE_WORLD,
  CONTACT_GAP,
  DEFAULT_MOTION,
  type MotionConfig,
} from "./config";
import { clamp, expBlend, hexToRgba, phaseFromId, smoothstep } from "./math";
import type { LiquidBlob, LiquidEvent, RenderBlob } from "./types";

const MIN_PACE = 0.6;
const PACE_SMOOTH = 3.2;
const PLAYER_BASE_MASS = Math.PI * 1.1 * 1.1;

function ellipseSupport(axes: Vec2, dirX: number, dirY: number): number {
  const len = Math.hypot(dirX, dirY);
  if (len < 1e-8) return Math.max(axes.x, axes.y);
  const nx = dirX / len;
  const ny = dirY / len;
  return Math.hypot(axes.x * nx, axes.y * ny);
}

function surfaceGap(a: LiquidBlob, b: LiquidBlob): number {
  const dx = b.position.x - a.position.x;
  const dy = b.position.y - a.position.y;
  const dist = Math.hypot(dx, dy);
  const ra = ellipseSupport(a.axes, dx, dy);
  const rb = ellipseSupport(b.axes, -dx, -dy);
  return dist - ra - rb;
}

function targetPace(
  readyCount: number,
  targetReady: number,
  generationStatus: string | null,
  mutating: boolean,
): number {
  const target = Math.max(1, targetReady);
  const fill = Math.min(1, readyCount / target);
  let pace = MIN_PACE + (1 - MIN_PACE) * fill ** 0.55;
  if (generationStatus === "generating") pace = Math.min(pace, 0.7);
  else if (
    generationStatus === "paused" ||
    generationStatus === "needs_openai_key" ||
    generationStatus === "needs_opencode" ||
    generationStatus?.startsWith("error:")
  ) {
    pace = Math.min(pace, 0.75);
  }
  if (mutating) pace = Math.min(pace, 0.75);
  return Math.max(MIN_PACE, Math.min(1, pace));
}

export type WorldHooks = {
  onMoved: (pos: [number, number, number], distanceDelta: number) => void;
  onCollect: (objectId: string) => void;
  onWalkSpeed: (speed: number) => void;
};

export type SyncContext = {
  proposals: CodeProposalObject[];
  visibilityRadius: number;
  interactionRadius: number;
  speed: number;
  targetReady: number;
  generationStatus: string | null;
  mutating: boolean;
  reducedMotion: boolean;
  paused: boolean;
};

export class LiquidWorldSim {
  readonly config: MotionConfig;
  camera: Camera;
  player: LiquidBlob;
  entities: LiquidBlob[] = [];
  events: LiquidEvent[] = [];
  accum = 0;
  time = 0;
  pace = 1;
  paused = false;
  reducedMotion = false;
  /** Wish velocity in world units/s from merged input. */
  wishVel: Vec2 = { x: 0, y: 0 };
  private absorbingId: string | null = null;
  private applied = new Set<string>();
  private lastSpeedReport = -1;
  private speedAccum = 0;
  private basePlayerAxes: Vec2 = { x: 1.1, y: 1.1 };
  private lastOrient: Vec2 = { x: 1, y: 0 };
  private syncCtx: SyncContext | null = null;
  private fogIds = ["fog-0", "fog-1", "fog-2"];

  constructor(
    viewportW: number,
    viewportH: number,
    start: Vec2,
    private hooks: WorldHooks,
    config: MotionConfig = DEFAULT_MOTION,
  ) {
    this.config = { ...config };
    this.camera = createCamera(viewportW, viewportH, config.zoomDefault);
    this.camera.center = { ...start };
    const tint = hexToRgba("#2a3a48");
    this.player = {
      id: "player",
      kind: "player",
      position: { ...start },
      velocity: { x: 0, y: 0 },
      mass: PLAYER_BASE_MASS,
      baseAxes: { ...this.basePlayerAxes },
      axes: { ...this.basePlayerAxes },
      orient: { x: 1, y: 0 },
      stretch: 1,
      phase: { kind: "free" },
      materialTint: tint,
      breathePhase: 0,
      title: "",
      subtitle: "",
      detail: "",
      status: "player",
      objectId: null,
    };
  }

  resize(w: number, h: number) {
    this.camera.viewport = { x: w, y: h };
  }

  setZoom(z: number) {
    this.camera.zoom = clamp(z, this.config.zoomMin, this.config.zoomMax);
  }

  getZoom(): number {
    return this.camera.zoom;
  }

  setWishVelocity(v: Vec2) {
    this.wishVel = v;
  }

  cancelAbsorption() {
    if (!this.absorbingId) return;
    const ent = this.entities.find((e) => e.id === this.absorbingId);
    if (ent?.phase.kind !== "absorbing" || !ent.phase.cancelable) return;
    ent.phase = { kind: "free" };
    this.events.push({ type: "AbsorptionCancelled", id: ent.id });
    this.absorbingId = null;
  }

  sync(ctx: SyncContext) {
    this.syncCtx = ctx;
    this.paused = ctx.paused;
    this.reducedMotion = ctx.reducedMotion;

    const visibleStatuses = new Set(["ready", "failed", "stale"]);
    const keep = new Set<string>();

    for (const p of ctx.proposals) {
      if (!visibleStatuses.has(p.status)) continue;
      const dx = p.position[0] - this.player.position.x;
      const dy = p.position[2] - this.player.position.y;
      if (Math.hypot(dx, dy) > ctx.visibilityRadius + 4) continue;
      keep.add(p.id);

      let ent = this.entities.find((e) => e.id === p.id);
      const visual = proposalStatusVisual(p.status);
      const tint = hexToRgba(visual.color);
      tint[3] = visual.opacity;
      const axes = measureProposalAxes(p.text);

      if (!ent) {
        ent = {
          id: p.id,
          kind: "proposal",
          position: { x: p.position[0], y: p.position[2] },
          velocity: { x: 0, y: 0 },
          mass: Math.PI * axes.x * axes.y,
          baseAxes: { ...axes },
          axes: { ...axes },
          orient: { x: 1, y: 0 },
          stretch: 1,
          phase: { kind: "free" },
          materialTint: tint,
          breathePhase: phaseFromId(p.id) * Math.PI * 2,
          title: p.text,
          subtitle: p.summary || "",
          detail: p.why || "",
          status: p.status,
          objectId: p.id,
        };
        this.entities.push(ent);
      } else if (ent.phase.kind === "free") {
        ent.position.x = p.position[0];
        ent.position.y = p.position[2];
        ent.baseAxes = { ...axes };
        ent.materialTint = tint;
        ent.title = p.text;
        ent.subtitle = p.summary || "";
        ent.detail = p.why || "";
        ent.status = p.status;
      }
    }

    this.entities = this.entities.filter((e) => {
      if (e.kind === "fog") return true;
      if (e.phase.kind === "absorbing") return true;
      if (e.phase.kind === "consumed") return false;
      return keep.has(e.id);
    });

    this.syncFog(ctx);
  }

  private syncFog(ctx: SyncContext) {
    const show = ctx.generationStatus === "generating";
    if (!show) {
      this.entities = this.entities.filter((e) => e.kind !== "fog");
      return;
    }
    for (let i = 0; i < this.fogIds.length; i++) {
      const id = this.fogIds[i];
      let fog = this.entities.find((e) => e.id === id);
      const a = (i / 3) * Math.PI * 2 + 0.4 + this.time * 0.15;
      const r = ctx.visibilityRadius * 0.85;
      const x = this.player.position.x + Math.cos(a) * r;
      const y = this.player.position.y + Math.sin(a) * r;
      const axes = { x: 0.8, y: 0.8 };
      const tint: [number, number, number, number] = [0.42, 0.46, 0.5, 0.45];
      if (!fog) {
        fog = {
          id,
          kind: "fog",
          position: { x, y },
          velocity: { x: 0, y: 0 },
          mass: Math.PI * 0.64,
          baseAxes: axes,
          axes: { ...axes },
          orient: { x: 1, y: 0 },
          stretch: 1,
          phase: { kind: "free" },
          materialTint: tint,
          breathePhase: i,
          title: "",
          subtitle: "",
          detail: "",
          status: "fog",
          objectId: null,
        };
        this.entities.push(fog);
      } else {
        fog.position.x = x;
        fog.position.y = y;
      }
    }
  }

  step(frameDt: number) {
    if (this.paused) return;
    const dt = Math.min(frameDt, 0.05);
    this.accum += dt;
    let steps = 0;
    while (
      this.accum >= this.config.fixedDt &&
      steps < this.config.maxCatchUpSteps
    ) {
      this.fixedStep(this.config.fixedDt);
      this.accum -= this.config.fixedDt;
      steps++;
    }
    this.camera.center.x = this.player.position.x;
    this.camera.center.y = this.player.position.y;
    this.applyAdaptiveZoom();
  }

  private applyAdaptiveZoom() {
    const massScale = Math.sqrt(this.player.mass / PLAYER_BASE_MASS);
    const target = clamp(
      this.config.zoomDefault / Math.max(1, massScale * 0.35 + 0.65),
      this.config.zoomMin,
      this.config.zoomMax,
    );
    // Ease toward adaptive floor without fighting large manual zoom out.
    if (this.camera.zoom > target) {
      this.camera.zoom = lerpZoom(this.camera.zoom, target, 0.02);
    }
  }

  private fixedStep(dt: number) {
    this.time += dt;
    const ctx = this.syncCtx;
    const speedCap = Math.max(3, ctx?.speed ?? 5.5);
    const readyCount =
      ctx?.proposals.filter((p) => p.status === "ready").length ?? 0;
    const desired = targetPace(
      readyCount,
      ctx?.targetReady ?? 10,
      ctx?.generationStatus ?? null,
      ctx?.mutating ?? false,
    );
    this.pace += (desired - this.pace) * expBlend(PACE_SMOOTH, dt);
    const cap = speedCap * 1.15 * this.pace;

    const wx = this.wishVel.x;
    const wy = this.wishVel.y;
    const wLen = Math.hypot(wx, wy);
    let tx = 0;
    let ty = 0;
    if (wLen > 1e-6) {
      const s = Math.min(1, wLen) * cap;
      tx = (wx / wLen) * s;
      ty = (wy / wLen) * s;
    }
    const k = expBlend(this.config.velocityResponse, dt);
    this.player.velocity.x += (tx - this.player.velocity.x) * k;
    this.player.velocity.y += (ty - this.player.velocity.y) * k;

    const sp = Math.hypot(this.player.velocity.x, this.player.velocity.y);
    if (sp > cap * 1.05) {
      const s = (cap * 1.05) / sp;
      this.player.velocity.x *= s;
      this.player.velocity.y *= s;
    }

    const prevX = this.player.position.x;
    const prevY = this.player.position.y;
    this.player.position.x += this.player.velocity.x * dt;
    this.player.position.y += this.player.velocity.y * dt;

    const distDelta = Math.hypot(
      this.player.position.x - prevX,
      this.player.position.y - prevY,
    );
    if (distDelta > 1e-4) {
      this.hooks.onMoved(
        [this.player.position.x, 0, this.player.position.y],
        distDelta,
      );
    }

    this.speedAccum += dt;
    const absSpeed = Math.hypot(this.player.velocity.x, this.player.velocity.y);
    if (
      this.speedAccum >= 0.15 ||
      Math.abs(absSpeed - this.lastSpeedReport) > 0.2
    ) {
      this.speedAccum = 0;
      if (Math.abs(absSpeed - this.lastSpeedReport) > 0.05) {
        this.lastSpeedReport = absSpeed;
        this.hooks.onWalkSpeed(absSpeed);
      }
    }

    this.updateStretch(this.player, dt);
    this.updateBreathing(this.player);

    this.stepAttraction(dt);
    this.stepAbsorption(dt);

    for (const e of this.entities) {
      if (e.kind === "fog") {
        this.updateBreathing(e);
        continue;
      }
      if (e.phase.kind === "free") {
        this.updateStretch(e, dt);
        this.updateBreathing(e);
      }
    }
  }

  private updateStretch(blob: LiquidBlob, dt: number) {
    const sp = Math.hypot(blob.velocity.x, blob.velocity.y);
    if (sp > 0.15) {
      this.lastOrient = {
        x: blob.velocity.x / sp,
        y: blob.velocity.y / sp,
      };
      blob.orient = { ...this.lastOrient };
      const target = lerpStretch(
        1,
        this.config.maxStretch,
        clamp(sp / 4, 0, 1),
      );
      blob.stretch += (target - blob.stretch) * expBlend(8, dt);
    } else {
      blob.orient = { ...this.lastOrient };
      blob.stretch += (1 - blob.stretch) * expBlend(6, dt);
    }
    const s = blob.stretch;
    blob.axes.x = blob.baseAxes.x * s;
    blob.axes.y = blob.baseAxes.y / s;
  }

  private updateBreathing(blob: LiquidBlob) {
    if (this.reducedMotion) {
      blob.axes.x = blob.baseAxes.x * blob.stretch;
      blob.axes.y = blob.baseAxes.y / blob.stretch;
      return;
    }
    const amp = this.config.breathingAmplitude;
    const freq = this.config.breathingFrequency;
    const w =
      1 + amp * Math.sin(this.time * Math.PI * 2 * freq + blob.breathePhase);
    blob.axes.x = blob.baseAxes.x * blob.stretch * w;
    blob.axes.y = (blob.baseAxes.y / blob.stretch) * w;
  }

  private stepAttraction(dt: number) {
    if (this.absorbingId) return;
    const range = ATTRACTION_RANGE_WORLD;
    for (const e of this.entities) {
      if (e.kind !== "proposal" || e.phase.kind !== "free") continue;
      if (e.status !== "ready") continue;
      const gap = surfaceGap(this.player, e);
      if (gap > range) continue;
      const t = 1 - clamp(Math.max(0, gap) / range, 0, 1);
      const dx = this.player.position.x - e.position.x;
      const dy = this.player.position.y - e.position.y;
      const d = Math.hypot(dx, dy) || 1;
      if (gap > CONTACT_GAP) {
        const force = t * t * ATTRACTION_ACCEL_WORLD;
        e.velocity.x += (dx / d) * force * dt;
        e.velocity.y += (dy / d) * force * dt;
        const v = Math.hypot(e.velocity.x, e.velocity.y);
        if (v > 8) {
          e.velocity.x *= 8 / v;
          e.velocity.y *= 8 / v;
        }
        e.position.x += e.velocity.x * dt;
        e.position.y += e.velocity.y * dt;
        e.velocity.x *= Math.exp(-3 * dt);
        e.velocity.y *= Math.exp(-3 * dt);
        e.orient = { x: dx / d, y: dy / d };
        e.stretch = lerpStretch(1, 1.15, t);
      } else {
        this.beginAbsorb(e);
        break;
      }
    }
  }

  private beginAbsorb(e: LiquidBlob) {
    if (this.absorbingId || !e.objectId) return;
    if (this.applied.has(e.objectId)) return;
    const duration =
      this.config.absorptionDurationMin +
      phaseFromId(e.id) *
        (this.config.absorptionDurationMax - this.config.absorptionDurationMin);
    e.phase = {
      kind: "absorbing",
      elapsed: 0,
      initialMass: e.mass,
      cancelable: true,
    };
    (e as LiquidBlob & { absorbDuration?: number }).absorbDuration = duration;
    (
      e as LiquidBlob & { absorbInitAxes?: { x: number; y: number } }
    ).absorbInitAxes = { ...e.baseAxes };
    (e as LiquidBlob & { prevTransferred?: number }).prevTransferred = 0;
    this.absorbingId = e.id;
    this.events.push({ type: "AbsorptionStarted", id: e.id });
  }

  private stepAbsorption(dt: number) {
    if (!this.absorbingId) return;
    const e = this.entities.find((b) => b.id === this.absorbingId);
    if (e?.phase.kind !== "absorbing") {
      this.absorbingId = null;
      return;
    }
    const duration =
      (e as LiquidBlob & { absorbDuration?: number }).absorbDuration ?? 1.1;
    e.phase.elapsed += dt;
    if (e.phase.elapsed >= this.config.absorbCancelWindow) {
      e.phase.cancelable = false;
    }

    // Pull toward player
    const dx = this.player.position.x - e.position.x;
    const dy = this.player.position.y - e.position.y;
    e.position.x += dx * Math.min(1, 8 * dt);
    e.position.y += dy * Math.min(1, 8 * dt);

    const u = clamp(e.phase.elapsed / duration, 0, 1);
    const transferred = e.phase.initialMass * smoothstep(0, 1, u);
    const prevTransferred =
      (e as LiquidBlob & { prevTransferred?: number }).prevTransferred ?? 0;
    const delta = Math.max(0, transferred - prevTransferred);
    (e as LiquidBlob & { prevTransferred?: number }).prevTransferred =
      transferred;

    e.mass = Math.max(1e-4, e.phase.initialMass - transferred);
    this.player.mass += delta;

    const remFrac = Math.max(0.01, e.mass / e.phase.initialMass);
    const initAxes = (
      e as LiquidBlob & { absorbInitAxes?: { x: number; y: number } }
    ).absorbInitAxes ?? { ...e.baseAxes };
    (
      e as LiquidBlob & { absorbInitAxes?: { x: number; y: number } }
    ).absorbInitAxes = initAxes;
    const s = Math.sqrt(remFrac);
    e.baseAxes.x = initAxes.x * s;
    e.baseAxes.y = initAxes.y * s;

    const pArea = this.player.mass / Math.PI;
    const pAspect =
      this.basePlayerAxes.x / Math.max(1e-4, this.basePlayerAxes.y);
    this.player.baseAxes.x = Math.sqrt(pArea * pAspect);
    this.player.baseAxes.y = Math.sqrt(pArea / pAspect);
    this.updateBreathing(this.player);
    this.updateBreathing(e);

    if (u >= 1) {
      const objectId = e.objectId;
      if (objectId && !this.applied.has(objectId)) {
        this.applied.add(objectId);
        this.events.push({
          type: "ThoughtCollected",
          id: e.id,
          objectId,
        });
        this.hooks.onCollect(objectId);
      }
      e.phase = { kind: "consumed" };
      this.absorbingId = null;
      this.entities = this.entities.filter((b) => b.id !== e.id);
    }
  }

  drainEvents(): LiquidEvent[] {
    const out = this.events;
    this.events = [];
    return out;
  }

  getRenderBlobs(maxCount: number): RenderBlob[] {
    const out: RenderBlob[] = [];
    const push = (b: LiquidBlob) => {
      if (out.length >= maxCount) return;
      out.push({
        x: b.position.x,
        y: b.position.y,
        ax: b.axes.x,
        ay: b.axes.y,
        cos: b.orient.x,
        sin: b.orient.y,
        r: b.materialTint[0],
        g: b.materialTint[1],
        b: b.materialTint[2],
        a: b.materialTint[3],
        kind: b.kind === "player" ? 0 : b.kind === "fog" ? 2 : 1,
      });
    };
    push(this.player);
    // Sort by distance for culling priority
    const sorted = [...this.entities].sort((a, b) => {
      const da = Math.hypot(
        a.position.x - this.player.position.x,
        a.position.y - this.player.position.y,
      );
      const db = Math.hypot(
        b.position.x - this.player.position.x,
        b.position.y - this.player.position.y,
      );
      return da - db;
    });
    for (const e of sorted) {
      if (e.phase.kind === "consumed") continue;
      push(e);
    }
    return out;
  }

  nearbyProposals(limit = 12): LiquidBlob[] {
    return this.entities
      .filter((e) => e.kind === "proposal" && e.phase.kind !== "consumed")
      .sort((a, b) => {
        const da = Math.hypot(
          a.position.x - this.player.position.x,
          a.position.y - this.player.position.y,
        );
        const db = Math.hypot(
          b.position.x - this.player.position.x,
          b.position.y - this.player.position.y,
        );
        return da - db;
      })
      .slice(0, limit);
  }

  resetPosition(p: Vec2) {
    this.player.position = { ...p };
    this.player.velocity = { x: 0, y: 0 };
    this.camera.center = { ...p };
    this.absorbingId = null;
    this.events.push({ type: "WorldReset" });
  }
}

function lerpStretch(a: number, b: number, t: number): number {
  return a + (b - a) * t;
}

function lerpZoom(a: number, b: number, t: number): number {
  return a + (b - a) * t;
}
