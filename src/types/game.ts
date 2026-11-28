export type Position = [number, number, number];

export type BaseObject = {
  id: string;
  text: string;
  position: Position;
  points: number;
  relatedTo: string[];
};

export type TextObject = BaseObject & {
  type: "text";
  collected: boolean;
};

export type ActionObject = BaseObject & {
  type: "action";
  icon: string;
  command: "commit";
  status: "available" | "running" | "completed" | "failed";
  collected?: boolean;
};

export type WorldObject = TextObject | ActionObject;

/** @deprecated Use TextObject */
export type Collectible = TextObject;

export type GitStatus = {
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

export type WalkSummary = {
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
  authorizedCommits: boolean;
  initialized: boolean;
  walks: WalkSummary[];
};

export type GameConstants = {
  speed: number;
  visibilityRadius: number;
  generationRadius: number;
  collectionRadius: number;
  chunkSize: number;
  textReward: number;
  commitReward: number;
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
};

export type CollectResult = {
  alreadyCollected: boolean;
  pointsAwarded: number;
  score: number;
  pendingCount: number;
  text: string;
};

export type ExecuteActionResult = {
  success: boolean;
  commitHash?: string | null;
  message: string;
  score?: number | null;
  pendingCount?: number | null;
};

export const DEFAULT_CONSTANTS: GameConstants = {
  speed: 3,
  visibilityRadius: 20,
  generationRadius: 40,
  collectionRadius: 1.2,
  chunkSize: 20,
  textReward: 10,
  commitReward: 100,
};

export function normalizeObject(dto: WorldObjectDto): WorldObject | null {
  if (dto.type === "action") {
    return {
      id: dto.id,
      type: "action",
      text: dto.text,
      position: dto.position,
      points: dto.points,
      relatedTo: dto.relatedTo ?? [],
      icon: dto.icon ?? "commit",
      command: "commit",
      status: (dto.status as ActionObject["status"]) ?? "available",
      collected: dto.collected,
    };
  }
  // "text" plus legacy word/sentence from older walks
  if (dto.type === "text" || dto.type === "word" || dto.type === "sentence") {
    return {
      id: dto.id,
      type: "text",
      text: dto.text,
      position: dto.position,
      points: dto.points,
      relatedTo: dto.relatedTo ?? [],
      collected: dto.collected,
    };
  }
  return null;
}
