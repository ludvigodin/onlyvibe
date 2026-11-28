import { invoke as tauriInvoke, isTauri } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import type {
  CollectResult,
  ExecuteActionResult,
  GitStatus,
  OpenRepositoryResult,
  Position,
  WalkState,
  WorldObjectDto,
} from "../types/game";

function ensureTauri(): void {
  if (!isTauri()) {
    throw new Error(
      "Walkvibe must run inside the desktop app window. Use `npm run tauri dev` (not the browser).",
    );
  }
}

async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  ensureTauri();
  try {
    return await tauriInvoke<T>(cmd, args);
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    if (message.includes("invoke") || message.includes("__TAURI")) {
      throw new Error(
        "Tauri bridge unavailable. Restart with `npm run tauri dev` and use the app window.",
      );
    }
    throw error instanceof Error ? error : new Error(message);
  }
}

export function runningInTauri(): boolean {
  return isTauri();
}

export async function pickRepositoryDirectory(): Promise<string | null> {
  ensureTauri();
  const selected = await open({
    directory: true,
    multiple: false,
    title: "Select a local folder",
  });
  if (typeof selected === "string") return selected;
  return null;
}

export async function checkGit(): Promise<string> {
  return invoke<string>("check_git");
}

export type StartupSession = {
  repository: OpenRepositoryResult | null;
  walk: WalkState | null;
};

export async function resumeLastSession(): Promise<StartupSession> {
  return invoke<StartupSession>("resume_last_session");
}

export type OpenAiKeyStatus = {
  configured: boolean;
  hint?: string | null;
};

export async function getOpenAiKeyStatus(): Promise<OpenAiKeyStatus> {
  return invoke<OpenAiKeyStatus>("get_openai_key_status");
}

export async function setOpenAiKey(apiKey: string): Promise<OpenAiKeyStatus> {
  return invoke<OpenAiKeyStatus>("set_openai_key", {
    args: { apiKey },
  });
}

export async function clearOpenAiKey(): Promise<OpenAiKeyStatus> {
  return invoke<OpenAiKeyStatus>("clear_openai_key");
}

export async function openRepository(path: string): Promise<OpenRepositoryResult> {
  return invoke<OpenRepositoryResult>("open_repository", {
    args: { path },
  });
}

export async function getRepositoryStatus(
  repositoryId: string,
): Promise<GitStatus> {
  return invoke<GitStatus>("get_repository_status", { repositoryId });
}

export async function createWalk(
  repositoryId: string,
  seed: string,
): Promise<WalkState> {
  return invoke<WalkState>("create_walk", {
    args: { repositoryId, seed },
  });
}

export async function loadWalk(sessionId: string): Promise<WalkState> {
  return invoke<WalkState>("load_walk", { sessionId });
}

export async function saveWalk(
  sessionId: string,
  position: Position,
  distance: number,
): Promise<void> {
  return invoke<void>("save_walk", {
    args: { sessionId, position, distance },
  });
}

export async function generateChunk(
  sessionId: string,
  position: Position,
): Promise<WorldObjectDto[]> {
  return invoke<WorldObjectDto[]>("generate_chunk", {
    args: { sessionId, position },
  });
}

export async function collectObject(
  sessionId: string,
  objectId: string,
): Promise<CollectResult> {
  return invoke<CollectResult>("collect_object", {
    args: { sessionId, objectId },
  });
}

export async function executeAction(
  sessionId: string,
  actionId: string,
): Promise<ExecuteActionResult> {
  return invoke<ExecuteActionResult>("execute_action", {
    args: { sessionId, actionId },
  });
}
