import assert from "node:assert/strict";
import { clamp, expBlend, hexToRgba, smoothstep } from "./math";

assert.equal(clamp(5, 0, 3), 3);
assert.equal(clamp(-1, 0, 3), 0);
assert.equal(smoothstep(0, 1, 0.5), 0.5);
assert.ok(expBlend(6, 1 / 60) > 0 && expBlend(6, 1 / 60) < 1);

{
  const c = hexToRgba("#1a6fa0");
  assert.ok(c[0] > 0.05 && c[0] < 0.2);
  assert.equal(c[3], 1);
}

console.log("math.test.ts ok");
