import { useEffect, useState } from "react";
import {
  getCachedProposalPreview,
  loadProposalPreview,
} from "../services/proposalPreviewCache";
import type { ProposalPreview } from "../types/game";

export function useProposalPreview(
  sessionId: string | null,
  objectId: string,
  proposalId: string,
  enabled: boolean,
) {
  const [preview, setPreview] = useState<ProposalPreview | null>(() => {
    if (!proposalId) return null;
    return getCachedProposalPreview(proposalId, objectId) ?? null;
  });

  useEffect(() => {
    if (!enabled || !sessionId || !proposalId) {
      return;
    }
    const cached = getCachedProposalPreview(proposalId, objectId);
    if (cached) {
      setPreview(cached);
      return;
    }
    let cancelled = false;
    void loadProposalPreview(sessionId, objectId, proposalId)
      .then((loaded) => {
        if (!cancelled) setPreview(loaded);
      })
      .catch(() => {
        if (!cancelled) setPreview(null);
      });
    return () => {
      cancelled = true;
    };
  }, [enabled, sessionId, objectId, proposalId]);

  return preview;
}
