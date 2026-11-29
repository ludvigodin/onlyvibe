import assert from "node:assert/strict";
import { createCamera, screenToWorld, worldToScreen } from "./camera";

{
  const cam = createCamera(800, 600, 1);
  cam.center = { x: 10, y: -4 };
  const worldPx = 48;
  const p = { x: 12, y: -2 };
  const s = worldToScreen(cam, p, worldPx);
  const back = screenToWorld(cam, s, worldPx);
  assert.ok(Math.abs(back.x - p.x) < 1e-9);
  assert.ok(Math.abs(back.y - p.y) < 1e-9);
}

{
  const cam = createCamera(1000, 1000, 1.5);
  cam.center = { x: 0, y: 0 };
  const mid = worldToScreen(cam, { x: 0, y: 0 }, 48);
  assert.equal(mid.x, 500);
  assert.equal(mid.y, 500);
}

console.log("camera.test.ts ok");
