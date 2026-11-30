import type { ProposalLayout } from "../text/layout";
import type { Vec2 } from "./camera";

type BlobId = string;

type BlobPhase =
  | { kind: "free" }
  | {
      kind: "absorbing";
      elapsed: number;
      duration: number;
      initialMass: number;
      initialAxes: Vec2;
      initialOffset: Vec2;
      startedByContact: boolean;
    }
  | { kind: "consumed" };

type BlobKind = "player" | "proposal" | "fog";

export type LiquidBlob = {
  id: BlobId;
  kind: BlobKind;
  position: Vec2;
  /** Server position that a free proposal drifts around. */
  anchor?: Vec2;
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
  label?: ProposalLayout;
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
