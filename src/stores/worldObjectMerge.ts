import type { WorldObject } from "../types/game";

/** Client-only statuses superseded by backend state during an in-flight mutation. */
const CLIENT_ONLY_PROPOSAL = new Set(["applying"]);
const CLIENT_ONLY_ACTION = new Set(["running"]);
const SERVER_PIPELINE_PROPOSAL = new Set([
  "queued",
  "discussing",
  "implementing",
  "failed",
  "done",
  "stale",
]);

function preferServerStatus(prev: WorldObject, next: WorldObject): WorldObject {
  if (prev.type === "proposal" && next.type === "proposal") {
    if (prev.status === "applying" && next.status === "ready") {
      return prev;
    }
    if (
      prev.status === "applying" &&
      SERVER_PIPELINE_PROPOSAL.has(next.status)
    ) {
      return next;
    }
    if (
      CLIENT_ONLY_PROPOSAL.has(prev.status) &&
      !CLIENT_ONLY_PROPOSAL.has(next.status)
    ) {
      return next;
    }
    if (
      CLIENT_ONLY_PROPOSAL.has(next.status) &&
      !CLIENT_ONLY_PROPOSAL.has(prev.status)
    ) {
      return prev;
    }
    return next;
  }
  if (prev.type === "action" && next.type === "action") {
    if (
      CLIENT_ONLY_ACTION.has(prev.status) &&
      !CLIENT_ONLY_ACTION.has(next.status)
    ) {
      return next;
    }
    if (
      CLIENT_ONLY_ACTION.has(next.status) &&
      !CLIENT_ONLY_ACTION.has(prev.status)
    ) {
      return prev;
    }
    return next;
  }
  return next;
}

export function mergeWorldObjects(
  existing: WorldObject[],
  incoming: WorldObject[],
  tombstones: Set<string>,
): WorldObject[] {
  const map = new Map<string, WorldObject>();
  for (const obj of existing) {
    if (tombstones.has(obj.id)) continue;
    if (obj.type === "proposal" && (obj.collected || obj.status === "stale"))
      continue;
    map.set(obj.id, obj);
  }
  for (const obj of incoming) {
    if (tombstones.has(obj.id)) continue;
    if (obj.type === "proposal" && (obj.collected || obj.status === "stale")) {
      map.delete(obj.id);
      continue;
    }
    const prev = map.get(obj.id);
    map.set(obj.id, prev ? preferServerStatus(prev, obj) : obj);
  }
  return Array.from(map.values());
}
