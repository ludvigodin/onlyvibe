import type { ProposalPreview } from "../types/game";
import { getProposalPreview } from "./tauri";

const cache = new Map<string, ProposalPreview>();
const inflight = new Map<string, Promise<ProposalPreview>>();

function cacheKey(proposalId: string, objectId: string) {
  return `${proposalId}:${objectId}`;
}

export function getCachedProposalPreview(
  proposalId: string,
  objectId: string,
): ProposalPreview | undefined {
  return cache.get(cacheKey(proposalId, objectId));
}

export async function loadProposalPreview(
  sessionId: string,
  objectId: string,
  proposalId: string,
): Promise<ProposalPreview> {
  const key = cacheKey(proposalId, objectId);
  const hit = cache.get(key);
  if (hit) return hit;

  const pending = inflight.get(key);
  if (pending) return pending;

  const job = getProposalPreview(sessionId, objectId)
    .then((preview) => {
      cache.set(key, preview);
      inflight.delete(key);
      return preview;
    })
    .catch((err) => {
      inflight.delete(key);
      throw err;
    });

  inflight.set(key, job);
  return job;
}
