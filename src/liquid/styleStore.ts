import {
  lerpPreset,
  loadStoredStyle,
  STYLE_PRESETS,
  type StyleId,
  type StylePreset,
  storeStyle,
} from "./styles/presets";

type Listener = () => void;

let currentId: StyleId = "energy";
let from: StylePreset = STYLE_PRESETS.energy;
let to: StylePreset = STYLE_PRESETS.energy;
let transitionT = 1;
let transitionMs = 600;
let transitionStart = 0;
const listeners = new Set<Listener>();

try {
  currentId = loadStoredStyle();
  from = STYLE_PRESETS[currentId];
  to = from;
} catch {
  /* ignore */
}

export function getStyleId(): StyleId {
  return currentId;
}

export function getActiveStyle(now = performance.now()): StylePreset {
  if (transitionT >= 1) return to;
  const elapsed = now - transitionStart;
  const t = Math.min(1, elapsed / Math.max(1, transitionMs));
  transitionT = t;
  if (t >= 1) return to;
  return lerpPreset(from, to, t);
}

export function setStyle(id: StyleId) {
  if (id === currentId && transitionT >= 1) return;
  from = getActiveStyle();
  to = STYLE_PRESETS[id];
  currentId = id;
  transitionMs = to.transitionMs;
  transitionStart = performance.now();
  transitionT = 0;
  storeStyle(id);
  for (const l of listeners) l();
}

export function subscribeStyle(fn: Listener): () => void {
  listeners.add(fn);
  return () => listeners.delete(fn);
}
