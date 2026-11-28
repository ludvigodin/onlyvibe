import { invoke as tauriInvoke, isTauri } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import type {
  ApplyProposalResult,
  DiscardFailedResult,
  RetryFailedResult,
  CreateWalkOptions,
  ExecuteActionResult,
  GitStatus,
  NearbyWorld,
  OpenRepositoryResult,
  Position,
  ProposalPreview,
  WalkState,
} from "../types/game";

function ensureTauri(): void {
  if (!isTauri()) {
    throw new Error(
      "OnlyVibe must run inside the desktop app window. Use `npm run tauri dev` (not the browser).",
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
  storage?: string | null;
};

export type OpenCodePreflight = {
  fixtureMode: boolean;
  available: boolean;
  path?: string | null;
};

export async function getOpenCodePreflight(): Promise<OpenCodePreflight> {
  return invoke<OpenCodePreflight>("get_opencode_preflight");
}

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

export async function openCodingRepository(
  path: string,
): Promise<OpenRepositoryResult> {
  return invoke<OpenRepositoryResult>("open_coding_repository", {
    args: { path },
  });
}

export type CodingPathProbe = {
  status: "ready" | "bootstrap" | "rejected";
  path: string;
  message?: string | null;
};

export async function probeCodingPath(path: string): Promise<CodingPathProbe> {
  return invoke<CodingPathProbe>("probe_coding_path", {
    args: { path },
  });
}

export async function bootstrapCodingRepository(
  path: string,
  description: string,
): Promise<OpenRepositoryResult> {
  return invoke<OpenRepositoryResult>("bootstrap_coding_repository", {
    args: { path, description },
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
  options: CreateWalkOptions,
): Promise<WalkState> {
  return invoke<WalkState>("create_walk", {
    args: {
      repositoryId,
      seed,
      consentUpload: options.consentUpload,
      consentApply: options.consentApply,
      consentCommit: options.consentCommit,
    },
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
): Promise<NearbyWorld> {
  return invoke<NearbyWorld>("generate_chunk", {
    args: { sessionId, position },
  });
}

export async function applyProposal(
  sessionId: string,
  objectId: string,
): Promise<ApplyProposalResult> {
  return invoke<ApplyProposalResult>("apply_proposal", {
    args: { sessionId, objectId },
  });
}

export async function retryFailedProposal(
  sessionId: string,
  objectId: string,
): Promise<RetryFailedResult> {
  return invoke<RetryFailedResult>("retry_failed_proposal", {
    args: { sessionId, objectId },
  });
}

export async function discardFailedEdits(
  sessionId: string,
  objectId: string,
): Promise<DiscardFailedResult> {
  return invoke<DiscardFailedResult>("discard_failed_edits", {
    args: { sessionId, objectId },
  });
}

export async function getProposalPreview(
  sessionId: string,
  objectId: string,
): Promise<ProposalPreview> {
  return invoke<ProposalPreview>("get_proposal_preview", {
    sessionId,
    objectId,
  });
}

export type BoardMessage = {
  id: number;
  walkId: string;
  ts: number;
  agent: string;
  channel: string;
  text: string;
};

export async function getBoardFeed(
  sessionId: string,
  limit = 50,
): Promise<BoardMessage[]> {
  return invoke<BoardMessage[]>("get_board_feed", {
    args: { sessionId, limit },
  });
}

export async function setCodingPaused(
  sessionId: string,
  paused: boolean,
): Promise<void> {
  return invoke<void>("set_coding_paused", {
    args: { sessionId, paused },
  });
}

export async function retryGeneration(sessionId: string): Promise<void> {
  return invoke<void>("retry_generation", { sessionId });
}

export async function repinCodingHead(sessionId: string): Promise<WalkState> {
  return invoke<WalkState>("repin_coding_head", { sessionId });
}

export async function executeAction(
  sessionId: string,
  actionId: string,
): Promise<ExecuteActionResult> {
  return invoke<ExecuteActionResult>("execute_action", {
    args: { sessionId, actionId },
  });
}
