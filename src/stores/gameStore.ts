import { create } from "zustand";
import {
  collectObject as collectObjectApi,
  createWalk,
  executeAction as executeActionApi,
  generateChunk,
  loadWalk,
  openRepository,
  resumeLastSession,
  saveWalk,
} from "../services/tauri";
import {
  DEFAULT_CONSTANTS,
  normalizeObject,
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
  collecting: Set<string>;
  setError: (error: string | null) => void;
  clearError: () => void;
  bootstrap: () => Promise<void>;
  registerRepository: (path: string) => Promise<OpenRepositoryResult>;
  startWalk: (seed: string) => Promise<void>;
  resumeWalk: (sessionId: string) => Promise<void>;
  applyWalkState: (state: Awaited<ReturnType<typeof createWalk>>) => void;
  setPosition: (position: Position, distanceDelta: number) => void;
  syncObjects: (dtos: WorldObjectDto[]) => void;
  refreshChunks: () => Promise<void>;
  tryCollect: (objectId: string) => Promise<void>;
  tryExecuteAction: (actionId: string) => Promise<void>;
  persistProgress: () => Promise<void>;
  returnToStart: () => void;
};

function mergeObjects(existing: WorldObject[], incoming: WorldObject[]): WorldObject[] {
  const map = new Map<string, WorldObject>();
  for (const obj of existing) {
    if (obj.type === "action" && obj.status === "completed") continue;
    if (obj.type !== "action" && obj.collected) continue;
    map.set(obj.id, obj);
  }
  for (const obj of incoming) {
    if (obj.type === "action" && obj.status === "completed") {
      map.delete(obj.id);
      continue;
    }
    if (obj.type !== "action" && obj.collected) {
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
  collecting: new Set(),

  setError: (error) => set({ error }),
  clearError: () => set({ error: null }),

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
      const repository = await openRepository(path);
      set({ repository, branch: repository.branch, repoPath: repository.path, busy: false });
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
      busy: false,
      error: null,
    });
  },

  startWalk: async (seed) => {
    const repo = get().repository;
    if (!repo) {
      set({ error: "Select a repository first" });
      return;
    }
    set({ busy: true, error: null });
    try {
      const state = await createWalk(repo.repositoryId, seed);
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

  syncObjects: (dtos) => {
    const incoming = dtos
      .map(normalizeObject)
      .filter((o): o is WorldObject => o != null);
    set((s) => ({ objects: mergeObjects(s.objects, incoming) }));
  },

  refreshChunks: async () => {
    const { sessionId, position } = get();
    if (!sessionId) return;
    try {
      const dtos = await generateChunk(sessionId, position);
      get().syncObjects(dtos);
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      set({ error: message });
    }
  },

  tryCollect: async (objectId) => {
    const { sessionId, collecting } = get();
    if (!sessionId || collecting.has(objectId)) return;
    const next = new Set(collecting);
    next.add(objectId);
    set({ collecting: next });
    // Optimistic hide
    set((s) => ({
      objects: s.objects.filter((o) => o.id !== objectId || o.type === "action"),
    }));
    try {
      const result = await collectObjectApi(sessionId, objectId);
      set({
        score: result.score,
        pendingCount: result.pendingCount,
      });
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      set({ error: message });
      await get().refreshChunks();
    } finally {
      const done = new Set(get().collecting);
      done.delete(objectId);
      set({ collecting: done });
    }
  },

  tryExecuteAction: async (actionId) => {
    const { sessionId } = get();
    if (!sessionId) return;
    set((s) => ({
      busy: true,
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
          score: result.score ?? s.score,
          pendingCount: result.pendingCount ?? 0,
          lastCommitHash: result.commitHash ?? null,
          objects: s.objects.filter((o) => o.id !== actionId),
          error: null,
        }));
      } else {
        set((s) => ({
          busy: false,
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
        error: message,
        objects: s.objects.map((o) =>
          o.id === actionId && o.type === "action"
            ? { ...o, status: "available" as const }
            : o,
        ),
      }));
    }
  },

  persistProgress: async () => {
    const { sessionId, position, distance } = get();
    if (!sessionId) return;
    try {
      await saveWalk(sessionId, position, distance);
    } catch {
      // Non-fatal during movement; surface on next interaction if needed
    }
  },

  returnToStart: () => {
    void get().persistProgress();
    set({
      screen: "start",
      sessionId: null,
      objects: [],
      lastCommitHash: null,
      error: null,
    });
  },
}));
