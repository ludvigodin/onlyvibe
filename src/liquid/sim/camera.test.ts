import assert from "node:assert/strict";
import {
  fitWalkZoom,
  WORLD_PX,
  ZOOM_DEFAULT,
} from "../../components/game/wordCloudMath";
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

{
  const width = 900;
  const height = 600;
  const cam = createCamera(width, height, fitWalkZoom(width, height));
  const east = worldToScreen(cam, { x: 9.2, y: 0 }, WORLD_PX);
  const north = worldToScreen(cam, { x: 0, y: -6.72 }, WORLD_PX);
  assert.ok(east.x <= width - 100, "leave room for a long proposal label");
  assert.ok(north.y >= 50, "leave room above the north side of the ring");
  assert.equal(fitWalkZoom(1280, 800), ZOOM_DEFAULT);
}

console.log("camera.test.ts ok");
