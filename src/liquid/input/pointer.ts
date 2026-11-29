import type { Vec2 } from "../sim/camera";
import { clamp } from "../sim/math";

export type PointerTravelState = {
  wishScreen: Vec2;
  active: boolean;
};

/**
 * Hold-to-travel: vector from viewport center to pointer, with dead zone.
 * Magnitude maps to 0..1 after dead zone / max radius.
 */
export function attachPointerTravel(
  el: HTMLElement,
  opts: {
    deadZoneCss: number;
    getCenter: () => Vec2;
    state: PointerTravelState;
  },
): () => void {
  let pointerId: number | null = null;

  const updateFromClient = (clientX: number, clientY: number) => {
    const c = opts.getCenter();
    const dx = clientX - c.x;
    const dy = clientY - c.y;
    const dist = Math.hypot(dx, dy);
    if (dist < opts.deadZoneCss) {
      opts.state.wishScreen = { x: 0, y: 0 };
      return;
    }
    const maxR = Math.max(80, Math.min(c.x, c.y) * 0.45);
    const mag = clamp(
      (dist - opts.deadZoneCss) / Math.max(1, maxR - opts.deadZoneCss),
      0,
      1,
    );
    opts.state.wishScreen = { x: (dx / dist) * mag, y: (dy / dist) * mag };
  };

  const clear = () => {
    opts.state.active = false;
    pointerId = null;
    opts.state.wishScreen = { x: 0, y: 0 };
  };

  const onDown = (e: PointerEvent) => {
    if (pointerId != null) return;
    if (e.button !== 0 && e.pointerType === "mouse") return;
    pointerId = e.pointerId;
    opts.state.active = true;
    el.setPointerCapture(e.pointerId);
    updateFromClient(e.clientX, e.clientY);
  };
  const onMove = (e: PointerEvent) => {
    if (pointerId !== e.pointerId) return;
    updateFromClient(e.clientX, e.clientY);
  };
  const onUp = (e: PointerEvent) => {
    if (pointerId !== e.pointerId) return;
    try {
      el.releasePointerCapture(e.pointerId);
    } catch {
      /* ignore */
    }
    clear();
  };
  const onCancel = (e: PointerEvent) => {
    if (pointerId !== e.pointerId) return;
    clear();
  };

  el.addEventListener("pointerdown", onDown);
  el.addEventListener("pointermove", onMove);
  el.addEventListener("pointerup", onUp);
  el.addEventListener("pointercancel", onCancel);
  el.addEventListener("lostpointercapture", clear);

  return () => {
    el.removeEventListener("pointerdown", onDown);
    el.removeEventListener("pointermove", onMove);
    el.removeEventListener("pointerup", onUp);
    el.removeEventListener("pointercancel", onCancel);
    el.removeEventListener("lostpointercapture", clear);
    clear();
  };
}

/** Merge keyboard/pad wish (already -1..1 axes) with pointer wish. */
export function mergeWish(
  keyWish: Vec2,
  pointerWish: Vec2,
  pointerActive: boolean,
): Vec2 {
  if (!pointerActive) return keyWish;
  const kLen = Math.hypot(keyWish.x, keyWish.y);
  const pLen = Math.hypot(pointerWish.x, pointerWish.y);
  if (pLen >= kLen) return pointerWish;
  return keyWish;
}
