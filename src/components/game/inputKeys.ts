/** Shared keyboard state for walk controls. Space is tracked separately from letter keys. */

const pressed = new Set<string>();

function normalizeKey(key: string): string {
  return key.length === 1 ? key.toLowerCase() : key.toLowerCase();
}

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

if (typeof window !== "undefined") {
  window.addEventListener("keydown", (e) => {
    if (isTypingTarget(e.target)) return;
    const k = normalizeKey(e.key);
    if (k === " " || k === "space") {
      pressed.add("space");
      e.preventDefault();
      return;
    }
    pressed.add(k);
  });
  window.addEventListener("keyup", (e) => {
    const k = normalizeKey(e.key);
    if (k === " " || k === "space") {
      pressed.delete("space");
      return;
    }
    pressed.delete(k);
  });
  window.addEventListener("blur", () => {
    pressed.clear();
  });
}

export type WalkInput = {
  forward: number;
  backward: number;
  left: number;
  right: number;
  jump: boolean;
};

export function readWalkInput(): WalkInput {
  return {
    forward: pressed.has("w") || pressed.has("arrowup") ? 1 : 0,
    backward: pressed.has("s") || pressed.has("arrowdown") ? 1 : 0,
    left: pressed.has("a") || pressed.has("arrowleft") ? 1 : 0,
    right: pressed.has("d") || pressed.has("arrowright") ? 1 : 0,
    jump: pressed.has("space"),
  };
}
