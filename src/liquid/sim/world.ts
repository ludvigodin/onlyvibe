import { proposalStatusVisual } from "../../components/game/proposalStatusVisual";
import type { CodeProposalObject } from "../../types/game";
import { layoutProposal } from "../text/layout";
import { type Camera, createCamera, type Vec2 } from "./camera";
import {
  CONTACT_GAP,
  DEFAULT_MOTION,
  type MotionConfig,
  SWALLOW_OVERLAP,
} from "./config";
import { clamp, expBlend, hexToRgba, phaseFromId, smoothstep } from "./math";
import type { LiquidBlob, LiquidEvent } from "./types";

const MIN_PACE = 0.6;
const PACE_SMOOTH = 3.2;
const PLAYER_BASE_MASS = Math.PI * 1.1 * 1.1;

const ATTRACTION_RANGE = 2.2;
const ATTRACTION_DRIFT = 0.38;

function surfaceRadius(
  blob: LiquidBlob,
  x: number,
  y: number,
  axes = blob.axes,
): number {
  const { x: cos, y: sin } = blob.orient;
  const u = ((x * cos + y * sin) / axes.x) ** 2;
  const v = ((y * cos - x * sin) / axes.y) ** 2;
  // Use the base rounded contour shared by the proposal materials.
  const distance =
    blob.kind === "proposal" ? 0.55 * (u + v) + 0.45 * Math.hypot(u, v) : u + v;
  return 1 / Math.sqrt(distance);
}

function surfaceGap(
  a: LiquidBlob,
  b: LiquidBlob,
  position = b.position,
  axes = b.axes,
): number {
  const dx = position.x - a.position.x;
  const dy = position.y - a.position.y;
  const distance = Math.hypot(dx, dy);
  if (distance < 1e-8) return -Math.min(a.axes.x, axes.x);
  return (
    distance -
    surfaceRadius(a, dx / distance, dy / distance) -
    surfaceRadius(b, dx / distance, dy / distance, axes)
  );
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
  private cancelledId: string | null = null;
  private lastSpeedReport = -1;
  private speedAccum = 0;
  private basePlayerAxes: Vec2 = { x: 1.1, y: 1.1 };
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
    const tint = hexToRgba("#168978");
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
    if (ent?.phase.kind !== "absorbing") return;
    this.player.mass -= ent.phase.initialMass - ent.mass;
    this.updatePlayerSize();
    ent.mass = ent.phase.initialMass;
    ent.baseAxes = ent.phase.initialAxes;
    ent.phase = { kind: "free" };
    this.updateBreathing(ent);
    this.cancelledId = ent.id;
    this.events.push({ type: "AbsorptionCancelled", id: ent.id });
    this.absorbingId = null;
  }

  swallowProposal(id: string) {
    if (this.paused || this.absorbingId) return;
    const proposal = this.entities.find((entity) => entity.id === id);
    if (proposal?.phase.kind === "free" && proposal.status === "ready") {
      this.beginAbsorb(proposal, false);
    }
  }

  restoreUnqueuedProposal(id: string) {
    if (this.applied.delete(id)) this.cancelledId = id;
  }

  sync(ctx: SyncContext) {
    this.syncCtx = ctx;
    this.paused = ctx.paused;
    this.reducedMotion = ctx.reducedMotion;
    if (
      this.absorbingId &&
      !ctx.proposals.some(
        (p) =>
          p.id === this.absorbingId && p.status === "ready" && !p.collected,
      )
    ) {
      this.cancelAbsorption();
    }

    const visibleStatuses = new Set(["ready", "failed", "stale"]);
    const keep = new Set<string>();

    for (const p of ctx.proposals) {
      if (p.status === "failed") this.applied.delete(p.id);
      if (
        p.collected ||
        !visibleStatuses.has(p.status) ||
        this.applied.has(p.id)
      )
        continue;
      const dx = p.position[0] - this.player.position.x;
      const dy = p.position[2] - this.player.position.y;
      if (Math.hypot(dx, dy) > ctx.visibilityRadius + 4) continue;
      keep.add(p.id);

      let ent = this.entities.find((e) => e.id === p.id);
      const visual = proposalStatusVisual(p.status);
      const tint = hexToRgba(visual.color);
      tint[3] = visual.opacity;
      const label =
        ent?.title === p.text && ent.label
          ? ent.label
          : layoutProposal(p.text, this.config.worldPx);
      const { axes } = label;

      if (!ent) {
        ent = {
          id: p.id,
          kind: "proposal",
          position: { x: p.position[0], y: p.position[2] },
          anchor: { x: p.position[0], y: p.position[2] },
          label,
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
        const anchor = ent.anchor ?? ent.position;
        ent.position.x += p.position[0] - anchor.x;
        ent.position.y += p.position[2] - anchor.y;
        ent.anchor = { x: p.position[0], y: p.position[2] };
        if (ent.label !== label) {
          ent.label = label;
          ent.baseAxes = { ...axes };
          ent.mass = Math.PI * axes.x * axes.y;
        }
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
  }

  private updatePlayerSize() {
    const growth = 1 - Math.sqrt(PLAYER_BASE_MASS / this.player.mass);
    const scale = 1 + 0.58 * Math.max(0, growth);
    this.player.baseAxes.x = this.basePlayerAxes.x * scale;
    this.player.baseAxes.y = this.basePlayerAxes.y * scale;
    this.updateBreathing(this.player);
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

    for (const entity of this.entities) {
      if (entity.phase.kind === "free") this.updateBreathing(entity);
    }
  }

  private updateStretch(blob: LiquidBlob, dt: number) {
    const speed = Math.hypot(blob.velocity.x, blob.velocity.y);
    const target = this.reducedMotion
      ? 1
      : lerpStretch(1, this.config.maxStretch, clamp(speed / 4, 0, 1));
    if (speed > 0.15) {
      blob.orient = { x: blob.velocity.x / speed, y: blob.velocity.y / speed };
    }
    blob.stretch += (target - blob.stretch) * expBlend(7, dt);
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
    for (const entity of this.entities) {
      if (!entity.anchor || entity.phase.kind !== "free") continue;
      const anchoredGap = surfaceGap(this.player, entity, entity.anchor);
      if (this.cancelledId === entity.id && anchoredGap > CONTACT_GAP) {
        this.cancelledId = null;
      }
      const available =
        entity.status === "ready" &&
        !this.absorbingId &&
        this.cancelledId !== entity.id;
      if (available && anchoredGap <= -SWALLOW_OVERLAP) {
        this.beginAbsorb(entity, true);
        continue;
      }
      const attraction =
        available && !this.reducedMotion
          ? 1 - smoothstep(0, ATTRACTION_RANGE, anchoredGap)
          : 0;
      const dx = this.player.position.x - entity.anchor.x;
      const dy = this.player.position.y - entity.anchor.y;
      const distance = Math.hypot(dx, dy) || 1;
      const offset = (attraction * ATTRACTION_DRIFT) / distance;
      const blend = expBlend(5, dt);
      entity.position.x +=
        (entity.anchor.x + dx * offset - entity.position.x) * blend;
      entity.position.y +=
        (entity.anchor.y + dy * offset - entity.position.y) * blend;
    }
  }

  private beginAbsorb(entity: LiquidBlob, startedByContact: boolean) {
    if (!entity.objectId || this.applied.has(entity.objectId)) return;
    const duration =
      this.config.absorptionDurationMin +
      phaseFromId(entity.id) *
        (this.config.absorptionDurationMax - this.config.absorptionDurationMin);
    entity.phase = {
      kind: "absorbing",
      elapsed: 0,
      duration,
      initialMass: entity.mass,
      initialAxes: { ...entity.baseAxes },
      initialOffset: {
        x: entity.position.x - this.player.position.x,
        y: entity.position.y - this.player.position.y,
      },
      startedByContact,
    };
    this.absorbingId = entity.id;
    this.events.push({ type: "AbsorptionStarted", id: entity.id });
  }

  private stepAbsorption(dt: number) {
    if (!this.absorbingId) return;
    const entity = this.entities.find((blob) => blob.id === this.absorbingId);
    if (entity?.phase.kind !== "absorbing") {
      this.absorbingId = null;
      return;
    }

    const phase = entity.phase;
    phase.elapsed += dt;
    const progress = clamp(phase.elapsed / phase.duration, 0, 1);
    if (
      phase.startedByContact &&
      progress < 0.5 &&
      surfaceGap(this.player, entity, entity.anchor, phase.initialAxes) >
        CONTACT_GAP
    ) {
      this.cancelAbsorption();
      return;
    }

    const remaining = 1 - smoothstep(0, 1, progress);
    entity.position.x =
      this.player.position.x + phase.initialOffset.x * remaining;
    entity.position.y =
      this.player.position.y + phase.initialOffset.y * remaining;
    const mass = phase.initialMass * remaining;
    this.player.mass += entity.mass - mass;
    entity.mass = mass;
    const scale = Math.sqrt(remaining);
    entity.baseAxes.x = phase.initialAxes.x * scale;
    entity.baseAxes.y = phase.initialAxes.y * scale;
    this.updatePlayerSize();
    this.updateBreathing(entity);

    if (progress < 1) return;
    // Complete the visual swallow before notifying the code application workflow.
    entity.phase = { kind: "consumed" };
    this.absorbingId = null;
    this.entities = this.entities.filter((blob) => blob.id !== entity.id);
    const objectId = entity.objectId;
    if (objectId && !this.applied.has(objectId)) {
      this.applied.add(objectId);
      this.events.push({ type: "ThoughtCollected", id: entity.id, objectId });
      this.hooks.onCollect(objectId);
    }
  }

  drainEvents(): LiquidEvent[] {
    const out = this.events;
    this.events = [];
    return out;
  }

  getVisibleBlobs(maxCount: number): LiquidBlob[] {
    const { center, viewport, zoom } = this.camera;
    const worldScale = this.config.worldPx * zoom;
    const halfWidth = viewport.x / (worldScale * 2);
    const halfHeight = viewport.y / (worldScale * 2);
    const visible = this.entities
      .filter((blob) => {
        const reach = Math.max(blob.axes.x, blob.axes.y) * 1.7;
        return (
          blob.phase.kind !== "consumed" &&
          Math.abs(blob.position.x - center.x) < halfWidth + reach &&
          Math.abs(blob.position.y - center.y) < halfHeight + reach
        );
      })
      .sort(
        (a, b) =>
          Math.hypot(a.position.x - center.x, a.position.y - center.y) -
          Math.hypot(b.position.x - center.x, b.position.y - center.y),
      );
    return [this.player, ...visible.slice(0, maxCount - 1)];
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
    this.cancelledId = null;
    this.applied.clear();
    this.entities = [];
    this.player.mass = PLAYER_BASE_MASS;
    this.player.stretch = 1;
    this.updatePlayerSize();
    this.events.push({ type: "WorldReset" });
  }
}

function lerpStretch(a: number, b: number, t: number): number {
  return a + (b - a) * t;
}
