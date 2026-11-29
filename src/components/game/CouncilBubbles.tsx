import { Billboard, Text } from "@react-three/drei";
import { useFrame } from "@react-three/fiber";
import { useEffect, useMemo, useRef } from "react";
import type { Group, Object3D } from "three";
import type { BoardMessage } from "../../services/tauri";
import { useGameStore } from "../../stores/gameStore";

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

  useFrame(({ clock, camera }) => {
    if (!group.current) return;
    group.current.position.copy(camera.position);
    group.current.quaternion.copy(camera.quaternion);
    const t = clock.elapsedTime;
    group.current.children.forEach((child: Object3D, i: number) => {
      const bob = Math.sin(t * 1.3 + i * 0.7) * 0.03;
      child.position.y = 0.48 + i * 0.22 + bob;
    });
  });

  const msgs = useMemo(() => {
    return boardFeed
      .filter((m) => COUNCIL_CHANNELS.has(m.channel))
      .slice(-MAX_BUBBLES);
  }, [boardFeed]);

  if (!mutating || !msgs.length) return null;

  return (
    <group ref={group} position={position}>
      {msgs.map((m, i) => {
        const x = ((i % 2) * 2 - 1) * (0.85 + (i % 3) * 0.12);
        const z = -2.1 - (i % 4) * 0.1;
        return (
          <Billboard key={m.id} follow position={[x, 0.48 + i * 0.22, z]}>
            <Text
              fontSize={0.11}
              color="#1a2228"
              anchorX="center"
              anchorY="middle"
              maxWidth={4.2}
              outlineWidth={0.008}
              outlineColor="#f4f8fb"
            >
              {formatBubble(m)}
            </Text>
          </Billboard>
        );
      })}
    </group>
  );
}
