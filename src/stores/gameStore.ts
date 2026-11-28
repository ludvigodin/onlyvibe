import { create } from "zustand";
import {
  applyProposal as applyProposalApi,
  bootstrapCodingRepository,
  createWalk,
  executeAction as executeActionApi,
  generateChunk,
  loadWalk,
  openCodingRepository,
  probeCodingPath,
  resumeLastSession,
  repinCodingHead as repinCodingHeadApi,
  retryGeneration as retryGenerationApi,
  saveWalk,
  setCodingPaused as setCodingPausedApi,
  type CodingPathProbe,
} from "../services/tauri";
import {
  DEFAULT_CONSTANTS,
  normalizeObject,
  type CreateWalkOptions,
  type GameConstants,
  type OpenRepositoryResult,
  type Position,
  type WorldObject,
  type WorldObjectDto,
} from "../types/game";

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
  setError: (error: string | null) => void;
  clearError: () => void;
  clearLastCommit: () => void;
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
  syncObjects: (dtos: WorldObjectDto[], revision?: number) => void;
  refreshChunks: () => Promise<void>;
  tryApplyProposal: (objectId: string) => Promise<void>;
  tryExecuteAction: (actionId: string) => Promise<void>;
  setPaused: (paused: boolean) => Promise<void>;
  retryGeneration: () => Promise<void>;
  continueOnCurrentHead: () => Promise<void>;
  persistProgress: () => Promise<void>;
  returnToStart: () => void;
};

function mergeObjects(
  existing: WorldObject[],
  incoming: WorldObject[],
  tombstones: Set<string>,
): WorldObject[] {
  const map = new Map<string, WorldObject>();
  for (const obj of existing) {
    if (tombstones.has(obj.id)) continue;
    if (obj.type === "proposal" && (obj.collected || obj.status === "stale")) continue;
    map.set(obj.id, obj);
  }
  for (const obj of incoming) {
    if (tombstones.has(obj.id)) continue;
    if (obj.type === "proposal" && (obj.collected || obj.status === "stale")) {
      map.delete(obj.id);
      continue;
    }
    map.set(obj.id, obj);
  }
  return Array.from(map.values());
}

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

  setError: (error) => set({ error }),
  clearError: () => set({ error: null }),
  clearLastCommit: () => set({ lastCommitHash: null }),

  bootstrap: async () => {
    if (get().booted) return;
    set({ busy: true, screen: "loading", error: null });
    try {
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
      set({ repository, branch: repository.branch, repoPath: repository.path, busy: false });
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

  syncObjects: (dtos, revision) => {
    const incoming = dtos
      .map(normalizeObject)
      .filter((o): o is WorldObject => o != null);
    set((s) => {
      if (revision != null && revision < s.workspaceRevision) {
        return s;
      }
      return {
        objects: mergeObjects(s.objects, incoming, s.tombstones),
        workspaceRevision: revision ?? s.workspaceRevision,
      };
    });
  },

  refreshChunks: async () => {
    const { sessionId, position, refreshEpoch } = get();
    if (!sessionId) return;
    const epoch = refreshEpoch + 1;
    set({ refreshEpoch: epoch });
    try {
      const nearby = await generateChunk(sessionId, position);
      if (get().refreshEpoch !== epoch || get().sessionId !== sessionId) return;
      get().syncObjects(nearby.objects, nearby.workspaceRevision);
      set({
        pendingCount: nearby.pendingCount,
        workspaceRevision: nearby.workspaceRevision,
        generationStatus: nearby.generationStatus ?? null,
        recoveryStatus: nearby.recoveryStatus ?? null,
        codingPaused: nearby.codingPaused,
        lastAppliedTitle: nearby.lastAppliedTitle ?? get().lastAppliedTitle,
      });
    } catch (e) {
      if (get().refreshEpoch !== epoch || get().sessionId !== sessionId) return;
      const message = e instanceof Error ? e.message : String(e);
      set({ error: message });
    }
  },

  tryApplyProposal: async (objectId) => {
    const { sessionId, mutating } = get();
    if (!sessionId || mutating) return;

    set((s) => ({
      mutating: true,
      objects: s.objects.map((o) =>
        o.id === objectId && o.type === "proposal"
          ? { ...o, status: "applying" as const }
          : o,
      ),
    }));

    try {
      const result = await applyProposalApi(sessionId, objectId);
      if (result.success && (result.applied || result.alreadyApplied)) {
        const tombs = new Set(get().tombstones);
        tombs.add(objectId);
        set((s) => ({
          mutating: false,
          score: result.score ?? s.score,
          pendingCount: result.pendingCount ?? s.pendingCount,
          workspaceRevision: result.workspaceRevision ?? s.workspaceRevision,
          lastAppliedTitle: result.title ?? s.lastAppliedTitle,
          tombstones: tombs,
          objects: s.objects.filter((o) => o.id !== objectId),
          error: null,
        }));
        await get().refreshChunks();
      } else {
        set((s) => ({
          mutating: false,
          error: result.message,
          objects: s.objects.map((o) =>
            o.id === objectId && o.type === "proposal"
              ? { ...o, status: "ready" as const }
              : o,
          ),
        }));
      }
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      set((s) => ({
        mutating: false,
        error: message,
        objects: s.objects.map((o) =>
          o.id === objectId && o.type === "proposal"
            ? { ...o, status: "ready" as const }
            : o,
        ),
      }));
    }
  },

  tryExecuteAction: async (actionId) => {
    const { sessionId, mutating } = get();
    if (!sessionId || mutating) return;
    set((s) => ({
      busy: true,
      mutating: true,
      objects: s.objects.map((o) =>
        o.id === actionId && o.type === "action"
          ? { ...o, status: "running" as const }
          : o,
      ),
    }));
    try {
      const result = await executeActionApi(sessionId, actionId);
      if (result.success) {
        set((s) => ({
          busy: false,
          mutating: false,
          score: result.score ?? s.score,
          pendingCount: result.pendingCount ?? 0,
          lastCommitHash: result.commitHash ?? null,
          // The Commit portal is reusable.
          objects: s.objects.map((o) =>
            o.id === actionId && o.type === "action"
              ? { ...o, status: "available" as const }
              : o,
          ),
          error: null,
        }));
        await get().refreshChunks();
      } else {
        set((s) => ({
          busy: false,
          mutating: false,
          error: result.message,
          score: result.score ?? s.score,
          pendingCount: result.pendingCount ?? s.pendingCount,
          objects: s.objects.map((o) =>
            o.id === actionId && o.type === "action"
              ? { ...o, status: "available" as const }
              : o,
          ),
        }));
      }
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      set((s) => ({
        busy: false,
        mutating: false,
        error: message,
        objects: s.objects.map((o) =>
          o.id === actionId && o.type === "action"
            ? { ...o, status: "available" as const }
            : o,
        ),
      }));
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
      set({ error: "Wait for the current apply/commit to finish before leaving" });
      return;
    }
    void get().persistProgress();
    set({
      screen: "start",
      sessionId: null,
      objects: [],
      lastCommitHash: null,
      lastAppliedTitle: null,
      recoveryStatus: null,
      generationStatus: null,
      tombstones: new Set(),
      error: null,
    });
  },
}));
