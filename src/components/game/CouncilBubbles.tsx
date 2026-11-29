import { Billboard, Text } from "@react-three/drei";
import { useFrame } from "@react-three/fiber";
import { useEffect, useRef } from "react";
import type { Group, Object3D } from "three";
import { useGameStore } from "../../stores/gameStore";

const MAX_BUBBLES = 8;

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
    if (!sessionId) return;
    void refreshBoardFeed();
    const ms = mutating ? 800 : 2500;
    const id = window.setInterval(() => void refreshBoardFeed(), ms);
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

  const msgs = boardFeed.slice(-MAX_BUBBLES);
  if (!msgs.length) return null;

  return (
    <group ref={group} position={position} visible={mutating || msgs.length > 0}>
      {msgs.map((m, i) => {
        const x = ((i % 2) * 2 - 1) * (0.85 + (i % 3) * 0.12);
        const z = -2.1 - (i % 4) * 0.1;
        const line = `${m.agent}: ${m.text}`.slice(0, 72);
        return (
          <Billboard key={m.id} follow position={[x, 0.48 + i * 0.22, z]}>
            <Text
              fontSize={mutating ? 0.12 : 0.1}
              color={mutating ? "#1a2228" : "#8a9a90"}
              anchorX="center"
              anchorY="middle"
              maxWidth={4.2}
              outlineWidth={0.008}
              outlineColor="#f4f8fb"
            >
              {line}
            </Text>
          </Billboard>
        );
      })}
    </group>
  );
}
