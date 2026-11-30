export type Position = [number, number, number];

type BaseObject = {
  id: string;
  text: string;
  position: Position;
  points: number;
  relatedTo: string[];
};

type ActionObject = BaseObject & {
  type: "action";
  icon: string;
  command: "commit";
  status: "available" | "running" | "failed";
  collected?: boolean;
};

export type CodeProposalObject = BaseObject & {
  type: "proposal";
  proposalId: string;
  summary: string;
  path: string;
  why?: string;
  effort?: string;
  likelyPaths?: string[];
  addedLines: number;
  removedLines: number;
  failReason?: string | null;
  status:
    | "ready"
    | "queued"
    | "discussing"
    | "implementing"
    | "done"
    | "applying"
    | "stale"
    | "failed";
  collected?: boolean;
};

export type WorldObject = ActionObject | CodeProposalObject;

export function isQueuedProposal(
  object: WorldObject,
): object is CodeProposalObject & {
  status: "queued" | "discussing" | "implementing";
} {
  return (
    object.type === "proposal" &&
    (object.status === "queued" ||
      object.status === "discussing" ||
      object.status === "implementing")
  );
}

type GitStatus = {
  available: boolean;
  version?: string | null;
  root?: string | null;
  branch?: string | null;
  head?: string | null;
  detached: boolean;
  mergeInProgress: boolean;
  rebaseInProgress: boolean;
  hasConflicts: boolean;
  hasStagedChanges: boolean;
  hasUnstagedChanges: boolean;
  identityOk: boolean;
  identityError?: string | null;
  safe: boolean;
  message: string;
};

type WalkSummary = {
  id: string;
  seed: string;
  score: number;
  distance: number;
  updatedAt: string;
};

export type OpenRepositoryResult = {
  repositoryId: string;
  path: string;
  branch: string;
  status: GitStatus;
  walks: WalkSummary[];
};

export type GameConstants = {
  speed: number;
  visibilityRadius: number;
  /** Ready proposals inside this distance count toward the refill target. */
  generationRadius: number;
  interactionRadius: number;
  chunkSize: number;
  proposalReward: number;
  commitReward: number;
  /** Ready ideas the fog ring aims to keep around the player. */
  targetReadyProposals: number;
};

export type WalkState = {
  sessionId: string;
  repositoryId: string;
  path: string;
  branch: string;
  seed: string;
  score: number;
  distance: number;
  position: Position;
  pendingCount: number;
  objects: WorldObjectDto[];
  constants: GameConstants;
  workspaceRevision: number;
  generationStatus?: string | null;
  recoveryStatus?: string | null;
  lastAppliedTitle?: string | null;
  codingPaused: boolean;
};

/** Raw IPC shape before normalization */
export type WorldObjectDto = {
  id: string;
  type: string;
  text: string;
  position: Position;
  points: number;
  relatedTo: string[];
  collected: boolean;
  icon?: string | null;
  command?: string | null;
  status?: string | null;
  proposalId?: string | null;
  summary?: string | null;
  path?: string | null;
  why?: string | null;
  effort?: string | null;
  likelyPaths?: string[] | null;
  addedLines?: number | null;
  removedLines?: number | null;
  failReason?: string | null;
};

export type RetryFailedResult = {
  success: boolean;
  message: string;
  objectId: string;
  proposalId: string;
};

export type DiscardFailedResult = {
  success: boolean;
  message: string;
  objectId: string;
  proposalId: string;
  restoredPaths: string[];
};

export type ApplyProposalResult = {
  success: boolean;
  applied: boolean;
  alreadyApplied: boolean;
  message: string;
  objectId: string;
  proposalId?: string | null;
  title?: string | null;
  pointsAwarded: number;
  score?: number | null;
  pendingCount?: number | null;
  workspaceRevision?: number | null;
  commitHash?: string | null;
  queued?: boolean;
};

export type CreateWalkOptions = {
  consentUpload: boolean;
  consentApply: boolean;
  consentCommit: boolean;
};

export type NearbyWorld = {
  objects: WorldObjectDto[];
  score: number;
  pendingCount: number;
  workspaceRevision: number;
  generationStatus?: string | null;
  recoveryStatus?: string | null;
  codingPaused: boolean;
  lastAppliedTitle?: string | null;
};

export const DEFAULT_CONSTANTS: GameConstants = {
  speed: 5.5,
  visibilityRadius: 20,
  generationRadius: 10,
  interactionRadius: 1.2,
  chunkSize: 20,
  proposalReward: 10,
  commitReward: 100,
  targetReadyProposals: 10,
};

const PROPOSAL_STATUSES = new Set([
  "ready",
  "queued",
  "discussing",
  "implementing",
  "done",
  "applying",
  "stale",
  "failed",
]);
const ACTION_STATUSES = new Set(["available", "running", "failed"]);

export function normalizeObject(dto: WorldObjectDto): WorldObject | null {
  if (dto.type === "action") {
    const status = dto.status ?? "available";
    if (
      !ACTION_STATUSES.has(status) ||
      (dto.command && dto.command !== "commit")
    ) {
      return null;
    }
    return {
      id: dto.id,
      type: "action",
      text: dto.text,
      position: dto.position,
      points: dto.points,
      relatedTo: dto.relatedTo ?? [],
      icon: dto.icon ?? "commit",
      command: "commit",
      status: status as ActionObject["status"],
      collected: dto.collected,
    };
  }
  if (dto.type === "proposal") {
    const status = dto.status ?? "ready";
    if (!PROPOSAL_STATUSES.has(status)) return null;
    if (!dto.proposalId) return null;
    return {
      id: dto.id,
      type: "proposal",
      text: dto.text,
      position: dto.position,
      points: dto.points,
      relatedTo: dto.relatedTo ?? [],
      proposalId: dto.proposalId,
      summary: dto.summary ?? "",
      path: dto.path ?? "",
      why: dto.why ?? "",
      effort: dto.effort ?? "",
      likelyPaths: dto.likelyPaths ?? [],
      addedLines: dto.addedLines ?? 0,
      removedLines: dto.removedLines ?? 0,
      failReason: dto.failReason ?? null,
      status: status as CodeProposalObject["status"],
      collected: dto.collected,
    };
  }
  return null;
}
