import { create } from "zustand";
import {
  applyProposal as applyProposalApi,
  type BoardMessage,
  bootstrapCodingRepository,
  type CodingPathProbe,
  createWalk,
  discardFailedEdits as discardFailedEditsApi,
  generateChunk,
  getBoardFeed,
  getOpenCodePreflight,
  loadWalk,
  type OpenCodePreflight,
  openCodingRepository,
  probeCodingPath,
  repinCodingHead as repinCodingHeadApi,
  resumeLastSession,
  retryFailedProposal as retryFailedProposalApi,
  retryGeneration as retryGenerationApi,
  saveWalk,
  setCodingPaused as setCodingPausedApi,
} from "../services/tauri";
import {
  type ApplyProposalResult,
  type CreateWalkOptions,
  DEFAULT_CONSTANTS,
  type GameConstants,
  isQueuedProposal,
  normalizeObject,
  type OpenRepositoryResult,
  type Position,
  type WorldObject,
} from "../types/game";
import { mergeWorldObjects } from "./worldObjectMerge";

type Screen = "loading" | "start" | "playing";

type GameStore = {
  screen: Screen;
  error: string | null;
  busy: boolean;
  booted: boolean;
  repository: OpenRepositoryResult | null;
  sessionId: string | null;
  seed: string;
  score: number;
  distance: number;
  pendingCount: number;
  position: Position;
  walkSpeed: number;
  branch: string;
  repoPath: string;
  objects: WorldObject[];
  constants: GameConstants;
  lastCommitHash: string | null;
  mutating: boolean;
  workspaceRevision: number;
  generationStatus: string | null;
  recoveryStatus: string | null;
  lastAppliedTitle: string | null;
  codingPaused: boolean;
  tombstones: Set<string>;
  refreshEpoch: number;
  feedPollEpoch: number;
  boardFeed: BoardMessage[];
  opencodePreflight: OpenCodePreflight | null;
  setError: (error: string | null) => void;
  clearError: () => void;
  clearLastCommit: () => void;
  setWalkSpeed: (speed: number) => void;
  setBoardFeed: (msgs: BoardMessage[]) => void;
  refreshBoardFeed: () => Promise<void>;
  bootstrap: () => Promise<void>;
  registerRepository: (path: string) => Promise<OpenRepositoryResult>;
  probePath: (path: string) => Promise<CodingPathProbe>;
  bootstrapRepository: (
    path: string,
    description: string,
  ) => Promise<OpenRepositoryResult>;
  startWalk: (seed: string, options: CreateWalkOptions) => Promise<void>;
  resumeWalk: (sessionId: string) => Promise<void>;
  applyWalkState: (state: Awaited<ReturnType<typeof createWalk>>) => void;
  setPosition: (position: Position, distanceDelta: number) => void;
  refreshChunks: (options?: { quiet?: boolean }) => Promise<void>;
  tryApplyProposal: (objectId: string) => Promise<boolean>;
  acceptProposalResult: (
    sessionId: string,
    result: ApplyProposalResult,
  ) => void;
  retryFailedProposal: (objectId: string) => Promise<void>;
  discardFailedEdits: (objectId: string) => Promise<void>;
  setPaused: (paused: boolean) => Promise<void>;
  retryGeneration: () => Promise<void>;
  continueOnCurrentHead: () => Promise<void>;
  persistProgress: () => Promise<void>;
  returnToStart: () => void;
  bumpFeedPoll: () => void;
};

export const useGameStore = create<GameStore>((set, get) => ({
  screen: "loading",
  error: null,
  busy: false,
  booted: false,
  repository: null,
  sessionId: null,
  seed: "",
  score: 0,
  distance: 0,
  pendingCount: 0,
  position: [0, 0, 0],
  walkSpeed: 0,
  branch: "",
  repoPath: "",
  objects: [],
  constants: DEFAULT_CONSTANTS,
  lastCommitHash: null,
  mutating: false,
  workspaceRevision: 0,
  generationStatus: null,
  recoveryStatus: null,
  lastAppliedTitle: null,
  codingPaused: false,
  tombstones: new Set(),
  refreshEpoch: 0,
  feedPollEpoch: 0,
  boardFeed: [],
  opencodePreflight: null,

  bumpFeedPoll: () => set((s) => ({ feedPollEpoch: s.feedPollEpoch + 1 })),

  setError: (error) => set({ error }),
  clearError: () => set({ error: null }),
  clearLastCommit: () => set({ lastCommitHash: null }),
  setWalkSpeed: (speed) => set({ walkSpeed: speed }),
  setBoardFeed: (msgs) => set({ boardFeed: msgs }),
  refreshBoardFeed: async () => {
    const { sessionId } = get();
    if (!sessionId) return;
    try {
      const msgs = await getBoardFeed(sessionId, 24);
      set({ boardFeed: msgs });
    } catch {
      /* non-fatal */
    }
  },

  bootstrap: async () => {
    if (get().booted) return;
    set({ busy: true, screen: "loading", error: null });
    try {
      void getOpenCodePreflight()
        .then((opencodePreflight) => set({ opencodePreflight }))
        .catch(() =>
          set({
            opencodePreflight: { fixtureMode: false, available: false },
          }),
        );
      const startup = await resumeLastSession();
      if (startup.walk) {
        if (startup.repository) {
          set({
            repository: startup.repository,
            branch: startup.repository.branch,
            repoPath: startup.repository.path,
          });
        }
        get().applyWalkState(startup.walk);
        set({ booted: true, busy: false });
        return;
      }
      if (startup.repository) {
        set({
          repository: startup.repository,
          branch: startup.repository.branch,
          repoPath: startup.repository.path,
          screen: "start",
          booted: true,
          busy: false,
        });
        return;
      }
      set({ screen: "start", booted: true, busy: false });
    } catch {
      set({ screen: "start", booted: true, busy: false });
    }
  },

  registerRepository: async (path) => {
    set({ busy: true, error: null });
    try {
      const repository = await openCodingRepository(path);
      set({
        repository,
        branch: repository.branch,
        repoPath: repository.path,
        busy: false,
      });
      return repository;
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      set({ busy: false, error: message });
      throw e;
    }
  },

  probePath: async (path) => {
    set({ busy: true, error: null });
    try {
      const probe = await probeCodingPath(path);
      set({ busy: false });
      if (probe.status === "rejected") {
        const message = probe.message || "This folder cannot be used";
        set({ error: message });
      }
      return probe;
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      set({ busy: false, error: message });
      throw e;
    }
  },

  bootstrapRepository: async (path, description) => {
    set({ busy: true, error: null });
    try {
      const repository = await bootstrapCodingRepository(path, description);
      set({
        repository,
        branch: repository.branch,
        repoPath: repository.path,
        seed: description.trim().slice(0, 80),
        busy: false,
      });
      return repository;
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      set({ busy: false, error: message });
      throw e;
    }
  },

  applyWalkState: (state) => {
    const objects = state.objects
      .map(normalizeObject)
      .filter((o): o is WorldObject => o != null);
    set({
      screen: "playing",
      sessionId: state.sessionId,
      seed: state.seed,
      score: state.score,
      distance: state.distance,
      pendingCount: state.pendingCount,
      position: state.position,
      branch: state.branch,
      repoPath: state.path,
      objects,
      constants: state.constants,
      workspaceRevision: state.workspaceRevision,
      generationStatus: state.generationStatus ?? null,
      recoveryStatus: state.recoveryStatus ?? null,
      lastAppliedTitle: state.lastAppliedTitle ?? null,
      codingPaused: state.codingPaused,
      tombstones: new Set(),
      busy: false,
      mutating: false,
      error: null,
    });
  },

  startWalk: async (seed, options) => {
    const repo = get().repository;
    if (!repo) {
      set({ error: "Select a repository first" });
      return;
    }
    set({ busy: true, error: null });
    try {
      void getOpenCodePreflight()
        .then((opencodePreflight) => set({ opencodePreflight }))
        .catch(() =>
          set({
            opencodePreflight: { fixtureMode: false, available: false },
          }),
        );
      const state = await createWalk(repo.repositoryId, seed, options);
      get().applyWalkState(state);
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      set({ busy: false, error: message });
    }
  },

  resumeWalk: async (sessionId) => {
    set({ busy: true, error: null });
    try {
      const state = await loadWalk(sessionId);
      get().applyWalkState(state);
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      set({ busy: false, error: message });
    }
  },

  setPosition: (position, distanceDelta) => {
    set((s) => ({
      position,
      distance: s.distance + Math.max(0, distanceDelta),
    }));
  },

  refreshChunks: async (options) => {
    const quiet = options?.quiet ?? false;
    const { sessionId, position, refreshEpoch } = get();
    if (!sessionId) return;
    const epoch = refreshEpoch + 1;
    set({ refreshEpoch: epoch });
    try {
      const nearby = await generateChunk(sessionId, position);
      if (get().refreshEpoch !== epoch || get().sessionId !== sessionId) return;
      set((s) => {
        if (nearby.workspaceRevision < s.workspaceRevision) return s;
        const incoming = nearby.objects
          .map(normalizeObject)
          .filter((o): o is WorldObject => o != null);
        // World snapshots include the entire queue even when it is out of view.
        const incomingIds = new Set(incoming.map((object) => object.id));
        const revised = nearby.workspaceRevision > s.workspaceRevision;
        const existing = s.objects.filter((object) => {
          if (isQueuedProposal(object)) return incomingIds.has(object.id);
          if (object.type !== "proposal" || object.status !== "ready") {
            return true;
          }
          // They also include every ready idea in view, so one that is missing there is gone.
          const distance = Math.hypot(
            object.position[0] - position[0],
            object.position[2] - position[2],
          );
          return !revised && distance > s.constants.visibilityRadius;
        });
        return {
          objects: mergeWorldObjects(existing, incoming, s.tombstones),
          score: nearby.score ?? s.score,
          pendingCount: nearby.pendingCount,
          workspaceRevision: nearby.workspaceRevision,
          generationStatus: nearby.generationStatus ?? null,
          recoveryStatus: nearby.recoveryStatus ?? null,
          codingPaused: nearby.codingPaused,
          lastAppliedTitle: nearby.lastAppliedTitle ?? s.lastAppliedTitle,
        };
      });
    } catch (e) {
      if (get().refreshEpoch !== epoch || get().sessionId !== sessionId) return;
      if (quiet) return;
      const message = e instanceof Error ? e.message : String(e);
      set({ error: message });
    }
  },

  tryApplyProposal: async (objectId) => {
    const { sessionId, objects, workspaceRevision } = get();
    const existing = objects.find((object) => object.id === objectId);
    if (
      !sessionId ||
      existing?.type !== "proposal" ||
      existing.status !== "ready"
    ) {
      return false;
    }

    // Keep the collected orb hidden while the backend records the queue receipt.
    set((s) => ({
      objects: s.objects.map((object) =>
        object.id === objectId ? { ...existing, status: "applying" } : object,
      ),
      error: null,
    }));
    const updateReceipt = (
      status: "ready" | "queued",
      error?: string,
      revision?: number | null,
    ) => {
      set((s) => {
        const stale =
          status === "ready" &&
          Math.max(s.workspaceRevision, revision ?? workspaceRevision) >
            workspaceRevision;
        return {
          objects: s.objects.flatMap((object) => {
            if (
              object.id !== objectId ||
              object.type !== "proposal" ||
              object.status !== "applying"
            ) {
              return [object];
            }
            return stale ? [] : [{ ...object, status }];
          }),
          error: error ?? s.error,
        };
      });
      void get().refreshChunks({ quiet: true });
    };

    try {
      const receipt = await applyProposalApi(sessionId, objectId);
      if (get().sessionId !== sessionId) return false;
      if (receipt.success && receipt.queued) {
        updateReceipt("queued");
        return true;
      }
      if (receipt.success && (receipt.applied || receipt.alreadyApplied)) {
        get().acceptProposalResult(sessionId, receipt);
        return true;
      }
      updateReceipt("ready", receipt.message, receipt.workspaceRevision);
    } catch (error) {
      if (get().sessionId === sessionId) {
        updateReceipt(
          "ready",
          error instanceof Error ? error.message : String(error),
        );
      }
    }
    return false;
  },

  acceptProposalResult: (sessionId, result) => {
    if (get().sessionId !== sessionId) return;
    if (result.success && (result.applied || result.alreadyApplied)) {
      set((s) => {
        const revision = result.workspaceRevision ?? s.workspaceRevision;
        const current = revision >= s.workspaceRevision;
        return {
          tombstones: new Set([...s.tombstones, result.objectId]),
          objects: s.objects.filter((object) => object.id !== result.objectId),
          score: current ? (result.score ?? s.score) : s.score,
          pendingCount: current
            ? (result.pendingCount ?? s.pendingCount)
            : s.pendingCount,
          workspaceRevision: Math.max(revision, s.workspaceRevision),
          lastAppliedTitle: current
            ? (result.title ?? s.lastAppliedTitle)
            : s.lastAppliedTitle,
          lastCommitHash: current
            ? (result.commitHash ?? s.lastCommitHash)
            : s.lastCommitHash,
        };
      });
    } else if (result.success && result.commitHash) {
      // A commit that failed earlier went through; the refresh below brings the rest.
      set({ lastCommitHash: result.commitHash, error: null });
    } else if (!result.success) {
      const missingOpenCode = result.message === "needs_opencode";
      set((s) => ({
        error: missingOpenCode ? null : result.message,
        generationStatus: missingOpenCode
          ? "needs_opencode"
          : s.generationStatus,
      }));
    }
    void get().refreshChunks({ quiet: true });
  },

  retryFailedProposal: async (objectId) => {
    const { sessionId, mutating } = get();
    if (!sessionId || mutating) return;
    set({ mutating: true, error: null });
    try {
      const result = await retryFailedProposalApi(sessionId, objectId);
      if (!result.success) {
        set({ mutating: false, error: result.message });
        return;
      }
      set({ mutating: false, error: null });
      await get().refreshChunks({ quiet: true });
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      set({ mutating: false, error: message });
    }
  },

  discardFailedEdits: async (objectId) => {
    const { sessionId, mutating } = get();
    if (!sessionId || mutating) return;
    set({ mutating: true, error: null });
    try {
      const result = await discardFailedEditsApi(sessionId, objectId);
      if (!result.success) {
        set({ mutating: false, error: result.message });
        return;
      }
      set({ mutating: false, error: null });
      await get().refreshChunks({ quiet: true });
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      set({ mutating: false, error: message });
    }
  },

  setPaused: async (paused) => {
    const { sessionId } = get();
    if (!sessionId) return;
    try {
      await setCodingPausedApi(sessionId, paused);
      set({
        codingPaused: paused,
        generationStatus: paused ? "paused" : null,
      });
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      set({ error: message });
    }
  },

  retryGeneration: async () => {
    const { sessionId } = get();
    if (!sessionId) return;
    try {
      await retryGenerationApi(sessionId);
      await get().refreshChunks();
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      set({ error: message });
    }
  },

  continueOnCurrentHead: async () => {
    const { sessionId } = get();
    if (!sessionId) return;
    set({ busy: true, error: null });
    try {
      const state = await repinCodingHeadApi(sessionId);
      get().applyWalkState(state);
      set({ busy: false, error: null });
      await get().refreshChunks();
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      set({ busy: false, error: message });
    }
  },

  persistProgress: async () => {
    const { sessionId, position, distance, mutating } = get();
    if (!sessionId || mutating) return;
    try {
      await saveWalk(sessionId, position, distance);
    } catch {
      // Non-fatal during movement; surface on next interaction if needed
    }
  },

  returnToStart: () => {
    if (get().mutating) {
      set({
        error: "Wait for the current apply/commit to finish before leaving",
      });
      return;
    }
    void get().persistProgress();
    void getOpenCodePreflight()
      .then((opencodePreflight) => set({ opencodePreflight }))
      .catch(() =>
        set({
          opencodePreflight: { fixtureMode: false, available: false },
        }),
      );
    set({
      screen: "start",
      sessionId: null,
      objects: [],
      walkSpeed: 0,
      boardFeed: [],
      lastCommitHash: null,
      lastAppliedTitle: null,
      recoveryStatus: null,
      generationStatus: null,
      tombstones: new Set(),
      error: null,
    });
  },
}));
