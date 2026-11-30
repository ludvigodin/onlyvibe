import { useEffect } from "react";
import { onProposalResult, runningInTauri } from "../../services/tauri";
import { useGameStore } from "../../stores/gameStore";
import { isQueuedProposal } from "../../types/game";

const CHUNK_MS = 1_200;

/**
 * Follow queued proposals while the backend works independently of the map.
 */
export function MutatingProgressPoller() {
  const mutating = useGameStore((s) => s.mutating);
  const queueActive = useGameStore((s) => s.objects.some(isQueuedProposal));
  const sessionId = useGameStore((s) => s.sessionId);
  const refreshChunks = useGameStore((s) => s.refreshChunks);
  const bumpFeedPoll = useGameStore((s) => s.bumpFeedPoll);
  const acceptProposalResult = useGameStore((s) => s.acceptProposalResult);

  useEffect(() => {
    if (!runningInTauri()) return;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void onProposalResult(({ sessionId, result }) => {
      if (!disposed) acceptProposalResult(sessionId, result);
    })
      .then((stop) => {
        if (disposed) stop();
        else unlisten = stop;
      })
      .catch(console.error);
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [acceptProposalResult]);

  useEffect(() => {
    if ((!mutating && !queueActive) || !sessionId) return;

    let cancelled = false;

    const tick = () => {
      if (cancelled) return;
      void refreshChunks({ quiet: true });
      bumpFeedPoll();
    };

    tick();
    const id = window.setInterval(tick, CHUNK_MS);
    return () => {
      cancelled = true;
      window.clearInterval(id);
    };
  }, [mutating, queueActive, sessionId, refreshChunks, bumpFeedPoll]);

  return null;
}
