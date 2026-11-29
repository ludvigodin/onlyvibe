import assert from "node:assert/strict";
import type { CodeProposalObject } from "../types/game";
import { mergeWorldObjects } from "./worldObjectMerge";

function proposal(
  id: string,
  status: CodeProposalObject["status"],
): CodeProposalObject {
  return {
    id,
    type: "proposal",
    text: "t",
    position: [0, 0, 0],
    points: 1,
    relatedTo: [],
    proposalId: `p-${id}`,
    summary: "",
    path: "a.ts",
    addedLines: 0,
    removedLines: 0,
    status,
  };
}

{
  const merged = mergeWorldObjects(
    [proposal("a", "applying")],
    [proposal("a", "discussing")],
    new Set(),
  );
  assert.equal(merged[0]?.status, "discussing");
}

{
  const merged = mergeWorldObjects(
    [proposal("a", "discussing")],
    [proposal("a", "applying")],
    new Set(),
  );
  assert.equal(merged[0]?.status, "discussing");
}

{
  const merged = mergeWorldObjects(
    [proposal("a", "applying")],
    [proposal("a", "ready")],
    new Set(),
  );
  assert.equal(merged[0]?.status, "applying");
}

{
  const merged = mergeWorldObjects(
    [proposal("a", "applying")],
    [proposal("a", "failed")],
    new Set(),
  );
  assert.equal(merged[0]?.status, "failed");
}
