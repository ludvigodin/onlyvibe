import { useEffect, useMemo, useRef } from "react";
import type { BoardMessage } from "../services/tauri";
import { useGameStore } from "../stores/gameStore";
import { isQueuedProposal } from "../types/game";

const MAX_BUBBLES = 6;

const COUNCIL_CHANNELS = new Set([
  "plan",
  "verify",
  "commit",
  "implement",
  "apply",
  "recovery",
]);

function formatBubble(m: BoardMessage): string {
  const text = m.text.replace(/^(Recommended|Follow-up):\s*/i, "").trim();
  const agent = m.agent.trim();
  if (!agent || text.toLowerCase().startsWith(agent.toLowerCase())) {
    return text.slice(0, 64);
  }
  return `${agent}: ${text}`.slice(0, 64);
}

/** Council chips anchored to screen center (player is always centered). */
export function CouncilBubblesScreen() {
  const root = useRef<HTMLDivElement>(null);
  const boardFeed = useGameStore((s) => s.boardFeed);
  const working = useGameStore((s) =>
    s.objects.some(
      (object) => isQueuedProposal(object) && object.status !== "queued",
    ),
  );
  const refreshBoardFeed = useGameStore((s) => s.refreshBoardFeed);
  const sessionId = useGameStore((s) => s.sessionId);
  const refreshEpoch = useGameStore((s) => s.refreshEpoch);
  const feedPollEpoch = useGameStore((s) => s.feedPollEpoch);

  // refreshEpoch / feedPollEpoch: restart polling when feed is invalidated.
  // biome-ignore lint/correctness/useExhaustiveDependencies: epoch triggers
  useEffect(() => {
    if (!sessionId || !working) return;
    void refreshBoardFeed();
    const id = window.setInterval(() => void refreshBoardFeed(), 800);
    return () => window.clearInterval(id);
  }, [sessionId, working, refreshBoardFeed, refreshEpoch, feedPollEpoch]);

  const msgs = useMemo(() => {
    return boardFeed
      .filter((m) => COUNCIL_CHANNELS.has(m.channel))
      .slice(-MAX_BUBBLES);
  }, [boardFeed]);

  if (!working || !msgs.length) return null;

  return (
    <div ref={root} className="liquid-council" aria-live="polite">
      {msgs.map((m) => (
        <div key={m.id} className="map-council-chip">
          {formatBubble(m)}
        </div>
      ))}
    </div>
  );
}
