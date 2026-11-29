import { Billboard, Text } from "@react-three/drei";
import { useFrame } from "@react-three/fiber";
import { useEffect, useMemo, useRef } from "react";
import type { Group, Object3D } from "three";
import type { BoardMessage } from "../../services/tauri";
import { useGameStore } from "../../stores/gameStore";
import { flowHub } from "./flowHub";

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

/** Stack council chat above the org avatar on the map. */
export function CouncilBubbles() {
  const group = useRef<Group>(null);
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

  useFrame(({ clock }) => {
    if (!group.current) return;
    const x = flowHub.ready ? flowHub.x : position[0];
    const z = flowHub.ready ? flowHub.z : position[2];
    group.current.position.set(x, 0, z);
    const t = clock.elapsedTime;
    group.current.children.forEach((child: Object3D, i: number) => {
      const bob = Math.sin(t * 1.3 + i * 0.7) * 0.04;
      child.position.y = 1.1 + i * 0.32 + bob;
    });
  });

  const msgs = useMemo(() => {
    return boardFeed
      .filter((m) => COUNCIL_CHANNELS.has(m.channel))
      .slice(-MAX_BUBBLES);
  }, [boardFeed]);

  if (!mutating || !msgs.length) return null;

  return (
    <group ref={group} position={[position[0], 0, position[2]]}>
      {msgs.map((m, i) => {
        const x = ((i % 2) * 2 - 1) * (0.55 + (i % 3) * 0.1);
        const z = ((i % 3) - 1) * 0.35;
        return (
          <Billboard key={m.id} follow position={[x, 1.1 + i * 0.32, z]}>
            <Text
              fontSize={0.34}
              color="#0a0e12"
              anchorX="center"
              anchorY="middle"
              maxWidth={5.5}
              outlineWidth={0.022}
              outlineColor="#ffffff"
            >
              {formatBubble(m)}
            </Text>
          </Billboard>
        );
      })}
    </group>
  );
}
