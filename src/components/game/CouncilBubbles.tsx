import { useEffect, useMemo, useRef } from "react";
import type { BoardMessage } from "../../services/tauri";
import { useGameStore } from "../../stores/gameStore";
import { flowHub } from "./flowHub";
import { WORLD_PX } from "./wordCloudMath";

const MAX_BUBBLES = 6;

/** Council / implement chat only — not recommender spawn noise. */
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

/** Stack council chat above the org on the DOM map. */
export function CouncilBubbles() {
  const root = useRef<HTMLDivElement>(null);
  const boardFeed = useGameStore((s) => s.boardFeed);
  const mutating = useGameStore((s) => s.mutating);
  const position = useGameStore((s) => s.position);
  const refreshBoardFeed = useGameStore((s) => s.refreshBoardFeed);
  const sessionId = useGameStore((s) => s.sessionId);
  const refreshEpoch = useGameStore((s) => s.refreshEpoch);
  const feedPollEpoch = useGameStore((s) => s.feedPollEpoch);

  useEffect(() => {
    if (!sessionId || !mutating) return;
    void refreshBoardFeed();
    const id = window.setInterval(() => void refreshBoardFeed(), 800);
    return () => window.clearInterval(id);
  }, [sessionId, refreshEpoch, feedPollEpoch, mutating, refreshBoardFeed]);

  useEffect(() => {
    let raf = 0;
    const tick = () => {
      raf = requestAnimationFrame(tick);
      if (!root.current) return;
      const x = flowHub.ready ? flowHub.x : position[0];
      const z = flowHub.ready ? flowHub.z : position[2];
      root.current.style.left = `${x * WORLD_PX}px`;
      root.current.style.top = `${z * WORLD_PX}px`;
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [position]);

  const msgs = useMemo(() => {
    return boardFeed
      .filter((m) => COUNCIL_CHANNELS.has(m.channel))
      .slice(-MAX_BUBBLES);
  }, [boardFeed]);

  if (!mutating || !msgs.length) return null;

  return (
    <div
      ref={root}
      className="map-council"
      style={{
        left: position[0] * WORLD_PX,
        top: position[2] * WORLD_PX,
      }}
    >
      {msgs.map((m) => (
        <div key={m.id} className="map-council-chip">
          {formatBubble(m)}
        </div>
      ))}
    </div>
  );
}
