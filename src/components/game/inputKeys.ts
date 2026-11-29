/** Keyboard + gamepad flow controls — mount via `bindFlowKeys()`. */

const pressed = new Set<string>();

let bound = false;
let unbindFn: (() => void) | null = null;

const STICK_DEADZONE = 0.18;
const LOOK_YAW_SPEED = 2.6;
const LOOK_PITCH_SPEED = 2.1;

function isTypingTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  const tag = target.tagName;
  return (
    tag === "INPUT" ||
    tag === "TEXTAREA" ||
    tag === "SELECT" ||
    target.isContentEditable
  );
}

/** Map physical keys so WASD works regardless of layout / Caps Lock. */
function codeToAction(code: string): string | null {
  switch (code) {
    case "KeyW":
    case "ArrowUp":
      return "forward";
    case "KeyS":
    case "ArrowDown":
      return "backward";
    case "KeyA":
    case "ArrowLeft":
      return "left";
    case "KeyD":
    case "ArrowRight":
      return "right";
    case "Space":
      return "up";
    case "ControlLeft":
    case "ControlRight":
    case "KeyC":
      return "down";
    default:
      return null;
  }
}

function onKeyDown(e: KeyboardEvent) {
  if (isTypingTarget(e.target)) return;
  const action = codeToAction(e.code);
  if (!action) return;
  if (action === "up") e.preventDefault();
  pressed.add(action);
}

function onKeyUp(e: KeyboardEvent) {
  const action = codeToAction(e.code);
  if (!action) return;
  pressed.delete(action);
}

function onBlur() {
  pressed.clear();
}

function onVisibility() {
  if (document.hidden) pressed.clear();
}

/** Idempotent: attach window capture listeners. Safe under Vite HMR. */
export function bindFlowKeys(): () => void {
  if (bound && unbindFn) return unbindFn;

  window.addEventListener("keydown", onKeyDown, true);
  window.addEventListener("keyup", onKeyUp, true);
  window.addEventListener("blur", onBlur);
  document.addEventListener("visibilitychange", onVisibility);
  bound = true;

  unbindFn = () => {
    window.removeEventListener("keydown", onKeyDown, true);
    window.removeEventListener("keyup", onKeyUp, true);
    window.removeEventListener("blur", onBlur);
    document.removeEventListener("visibilitychange", onVisibility);
    pressed.clear();
    bound = false;
    unbindFn = null;
  };
  return unbindFn;
}

export type FlowInput = {
  forward: number;
  backward: number;
  left: number;
  right: number;
  up: number;
  down: number;
};

export type FlowLookDelta = {
  yaw: number;
  pitch: number;
};

function applyDeadzone(v: number, zone = STICK_DEADZONE): number {
  const a = Math.abs(v);
  if (a < zone) return 0;
  const signed = v < 0 ? -1 : 1;
  return signed * ((a - zone) / (1 - zone));
}

function buttonValue(pad: Gamepad, index: number): number {
  const b = pad.buttons[index];
  if (!b) return 0;
  return typeof b.value === "number" ? b.value : b.pressed ? 1 : 0;
}

/** First connected pad (DualSense / DualShock / Xbox all expose standard mapping in Chromium). */
function activePad(): Gamepad | null {
  if (typeof navigator === "undefined" || !navigator.getGamepads) return null;
  const pads = navigator.getGamepads();
  for (let i = 0; i < pads.length; i++) {
    const p = pads[i];
    if (p && p.connected) return p;
  }
  return null;
}

function readPadMove(pad: Gamepad): FlowInput {
  // Standard mapping: left stick axes 0/1, d-pad 12–15, L2/R2 = 6/7, L1/R1 = 4/5
  const lx = applyDeadzone(pad.axes[0] ?? 0);
  const ly = applyDeadzone(pad.axes[1] ?? 0);
  const dpadU = buttonValue(pad, 12);
  const dpadD = buttonValue(pad, 13);
  const dpadL = buttonValue(pad, 14);
  const dpadR = buttonValue(pad, 15);
  const rise = Math.max(buttonValue(pad, 7), buttonValue(pad, 5)); // R2 / R1
  const sink = Math.max(buttonValue(pad, 6), buttonValue(pad, 4)); // L2 / L1

  const forward = Math.max(0, -ly) + dpadU;
  const backward = Math.max(0, ly) + dpadD;
  const left = Math.max(0, -lx) + dpadL;
  const right = Math.max(0, lx) + dpadR;

  return {
    forward: Math.min(1, forward),
    backward: Math.min(1, backward),
    left: Math.min(1, left),
    right: Math.min(1, right),
    up: Math.min(1, rise),
    down: Math.min(1, sink),
  };
}

function mergeInput(keyboard: FlowInput, pad: FlowInput | null): FlowInput {
  if (!pad) return keyboard;
  return {
    forward: Math.max(keyboard.forward, pad.forward),
    backward: Math.max(keyboard.backward, pad.backward),
    left: Math.max(keyboard.left, pad.left),
    right: Math.max(keyboard.right, pad.right),
    up: Math.max(keyboard.up, pad.up),
    down: Math.max(keyboard.down, pad.down),
  };
}

export function readFlowInput(): FlowInput {
  const keyboard: FlowInput = {
    forward: pressed.has("forward") ? 1 : 0,
    backward: pressed.has("backward") ? 1 : 0,
    left: pressed.has("left") ? 1 : 0,
    right: pressed.has("right") ? 1 : 0,
    up: pressed.has("up") ? 1 : 0,
    down: pressed.has("down") ? 1 : 0,
  };
  const pad = activePad();
  return mergeInput(keyboard, pad ? readPadMove(pad) : null);
}

/**
 * Right-stick look delta in radians for this frame.
 * Call from the camera loop with the frame `dt`.
 */
export function readFlowLookDelta(dt: number): FlowLookDelta {
  const pad = activePad();
  if (!pad) return { yaw: 0, pitch: 0 };
  // Standard mapping: right stick axes 2/3 (Y often inverted on pads — stick up = look up)
  const rx = applyDeadzone(pad.axes[2] ?? 0);
  const ry = applyDeadzone(pad.axes[3] ?? 0);
  return {
    yaw: -rx * LOOK_YAW_SPEED * dt,
    pitch: -ry * LOOK_PITCH_SPEED * dt,
  };
}

/** True when any gamepad is connected (for hints). */
export function isGamepadConnected(): boolean {
  return activePad() != null;
}

/** @deprecated Use readFlowInput — kept for any residual call sites. */
export const readWalkInput = readFlowInput;

if (import.meta.hot) {
  import.meta.hot.dispose(() => {
    unbindFn?.();
  });
}
