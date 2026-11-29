import type { Vec2 } from "./camera";

export type BlobId = string;

export type BlobPhase =
  | { kind: "free" }
  | {
      kind: "absorbing";
      elapsed: number;
      initialMass: number;
      cancelable: boolean;
    }
  | { kind: "consumed" };

export type BlobKind = "player" | "proposal" | "fog";

export type LiquidBlob = {
  id: BlobId;
  kind: BlobKind;
  position: Vec2;
  velocity: Vec2;
  mass: number;
  baseAxes: Vec2;
  /** Live axes after breathe/stretch/absorb. */
  axes: Vec2;
  /** Orientation as cos/sin of stretch direction. */
  orient: Vec2;
  stretch: number;
  phase: BlobPhase;
  materialTint: [number, number, number, number];
  breathePhase: number;
  /** Proposal label text (title). */
  title: string;
  subtitle: string;
  detail: string;
  status: string;
  objectId: string | null;
};

export type LiquidEvent =
  | { type: "AbsorptionStarted"; id: BlobId }
  | { type: "ThoughtCollected"; id: BlobId; objectId: string }
  | { type: "AbsorptionCancelled"; id: BlobId }
  | { type: "StyleChanged"; styleId: string }
  | { type: "WorldReset" };

export type RenderBlob = {
  x: number;
  y: number;
  ax: number;
  ay: number;
  cos: number;
  sin: number;
  r: number;
  g: number;
  b: number;
  a: number;
  kind: number; // 0 player, 1 proposal, 2 fog
};
