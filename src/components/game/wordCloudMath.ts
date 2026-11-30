/** Pixels per world unit on the map plane (before zoom scale). */
export const WORLD_PX = 48;

/** CSS map zoom scale clamps. */
export const ZOOM_DEFAULT = 1;
export const ZOOM_MIN = 0.65;
export const ZOOM_MAX = 1.75;

export function fitWalkZoom(width: number, height: number): number {
  // Frame the proposal ring with space for labels and the map controls.
  return Math.max(
    ZOOM_MIN,
    Math.min(ZOOM_DEFAULT, width / (22 * WORLD_PX), height / (16.5 * WORLD_PX)),
  );
}
