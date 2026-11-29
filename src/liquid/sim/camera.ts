export type Vec2 = { x: number; y: number };

export type Camera = {
  center: Vec2;
  viewport: Vec2;
  zoom: number;
};

export function createCamera(
  viewportW: number,
  viewportH: number,
  zoom: number,
): Camera {
  return {
    center: { x: 0, y: 0 },
    viewport: { x: viewportW, y: viewportH },
    zoom,
  };
}

export function worldToScreen(cam: Camera, p: Vec2, worldPx: number): Vec2 {
  return {
    x: (p.x - cam.center.x) * worldPx * cam.zoom + cam.viewport.x * 0.5,
    y: (p.y - cam.center.y) * worldPx * cam.zoom + cam.viewport.y * 0.5,
  };
}

export function screenToWorld(cam: Camera, p: Vec2, worldPx: number): Vec2 {
  return {
    x: (p.x - cam.viewport.x * 0.5) / (worldPx * cam.zoom) + cam.center.x,
    y: (p.y - cam.viewport.y * 0.5) / (worldPx * cam.zoom) + cam.center.y,
  };
}
