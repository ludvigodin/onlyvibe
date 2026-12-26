import assert from "node:assert/strict";
import { emit } from "@tauri-apps/api/event";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { onProposalResult } from "../services/tauri";
import type { ApplyProposalResult, CodeProposalObject } from "../types/game";
import { useGameStore } from "./gameStore";

const scope = globalThis as typeof globalThis & { isTauri?: boolean };
Object.defineProperty(scope, "window", { configurable: true, value: scope });
scope.isTauri = true;

const proposals: CodeProposalObject[] = ["first", "second"].map((id) => ({
  id,
  type: "proposal",
  text: id,
  position: [0, 0, 0],
  points: 10,
  relatedTo: [],
  proposalId: id,
  status: "ready",
  summary: "",
  path: "src/example.ts",
  addedLines: 0,
  removedLines: 0,
}));

const receipt = (id: string): ApplyProposalResult => ({
  success: true,
  applied: false,
  alreadyApplied: false,
  queued: true,
  message: "Queued",
  objectId: id,
  pointsAwarded: 0,
});

async function testQueueReceipts() {
  let liveObjects = proposals;
  let score = 0;
  let revision = 0;
  const pending = new Map<string, (receipt: ApplyProposalResult) => void>();
  mockIPC(
    (command, payload) => {
      if (command === "apply_proposal") {
        const { objectId } = (payload as { args: { objectId: string } }).args;
        return new Promise<ApplyProposalResult>((resolve) =>
          pending.set(objectId, resolve),
        );
      }
      if (command === "generate_chunk") {
        return {
          objects: liveObjects,
          score,
          workspaceRevision: revision,
          pendingCount: 0,
          generationStatus: "ready",
          codingPaused: false,
        };
      }
      throw new Error(`Unexpected IPC command: ${command}`);
    },
    { shouldMockEvents: true },
  );
  const store = useGameStore.getState;
  useGameStore.setState({
    sessionId: "walk",
    screen: "playing",
    objects: proposals,
  });
  const stop = await onProposalResult(({ sessionId, result }) =>
    store().acceptProposalResult(sessionId, result),
  );

  try {
    const first = store().tryApplyProposal("first");
    store().setPosition([1, 0, 0], 1);
    const second = store().tryApplyProposal("second");
    assert.deepEqual([...pending.keys()], ["first", "second"]);
    assert.equal(store().mutating, false);
    assert.deepEqual(store().position, [1, 0, 0]);

    liveObjects = [{ ...proposals[1], status: "queued" }];
    pending.get("second")?.(receipt("second"));
    assert.equal(await second, true);

    // A fast worker can finish before its queue receipt reaches the WebView.
    score = 10;
    revision = 1;
    await emit("proposal-result", {
      sessionId: "walk",
      result: {
        ...receipt("first"),
        queued: false,
        applied: true,
        score,
        workspaceRevision: revision,
        commitHash: "abc123",
      },
    });
    pending.get("first")?.(receipt("first"));
    assert.equal(await first, true);
    assert.equal(store().score, 10);
    assert.equal(store().lastCommitHash, "abc123");
    assert.deepEqual(
      store().objects.map(({ id, status }) => [id, status]),
      [["second", "queued"]],
    );

    // A commit that failed earlier can go through later, without an idea attached.
    await emit("proposal-result", {
      sessionId: "walk",
      result: { ...receipt(""), queued: false, commitHash: "def456" },
    });
    assert.equal(store().lastCommitHash, "def456");

    // A commit that landed but failed verification is an error, not a success.
    await emit("proposal-result", {
      sessionId: "walk",
      result: {
        ...receipt(""),
        success: false,
        queued: false,
        message: "Commit verification failed",
        commitHash: "bad789",
      },
    });
    assert.equal(store().lastCommitHash, "def456");
    assert.equal(store().error, "Commit verification failed");

    // A world snapshot can settle the queue even when a completion event was missed.
    liveObjects = [];
    score = 20;
    revision = 2;
    await store().refreshChunks();
    assert.equal(store().score, 20);
    assert.deepEqual(store().objects, []);
  } finally {
    stop();
    clearMocks();
  }
}

void testQueueReceipts().then(() => console.log("gameStore.test.ts ok"));
