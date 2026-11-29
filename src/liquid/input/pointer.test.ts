import assert from "node:assert/strict";
import { mergeWish } from "./pointer";

{
  const key = { x: 1, y: 0 };
  const ptr = { x: 0.2, y: 0.2 };
  const m = mergeWish(key, ptr, false);
  assert.equal(m.x, 1);
  assert.equal(m.y, 0);
}

{
  const key = { x: 0.1, y: 0 };
  const ptr = { x: 0.8, y: 0 };
  const m = mergeWish(key, ptr, true);
  assert.equal(m.x, 0.8);
}

console.log("pointer.test.ts ok");
