import { useEffect } from "react";
import { useGameStore } from "../../stores/gameStore";

const CHUNK_MS = 1_200;

/**
 * While `apply_proposal` (or commit) blocks IPC, poll world + board so HUD feed and
 * proposal statuses stay in sync with the backend pipeline.
 */
export function MutatingProgressPoller() {
  const mutating = useGameStore((s) => s.mutating);
  const sessionId = useGameStore((s) => s.sessionId);
  const refreshChunks = useGameStore((s) => s.refreshChunks);
  const bumpFeedPoll = useGameStore((s) => s.bumpFeedPoll);

  useEffect(() => {
    if (!mutating || !sessionId) return;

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
  }, [mutating, sessionId, refreshChunks, bumpFeedPoll]);

  return null;
}
