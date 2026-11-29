import { useMemo } from "react";
import * as THREE from "three";

const cache = new Map<string, THREE.CanvasTexture>();

function parseHex(color: string): { r: number; g: number; b: number } {
  const hex = color.replace("#", "").trim();
  const full =
    hex.length === 3
      ? hex
          .split("")
          .map((c) => c + c)
          .join("")
      : hex.padEnd(6, "0").slice(0, 6);
  const n = Number.parseInt(full, 16);
  return { r: (n >> 16) & 255, g: (n >> 8) & 255, b: n & 255 };
}

export type RadialGlowOpts = {
  size?: number;
  centerAlpha?: number;
  midStop?: number;
  /** Extra feather at the rim (0–1). Higher = more liquid wash. */
  feather?: number;
};

/**
 * Soft circular sprite with a long feathered falloff for fluid orbs.
 * Cached by color + params so markers share textures.
 */
export function getRadialGlowTexture(
  color: string,
  opts?: RadialGlowOpts,
): THREE.CanvasTexture {
  const size = opts?.size ?? 160;
  const centerAlpha = opts?.centerAlpha ?? 0.5;
  const midStop = opts?.midStop ?? 0.32;
  const feather = opts?.feather ?? 0.55;
  const key = `${color}|${size}|${centerAlpha}|${midStop}|${feather}`;
  const hit = cache.get(key);
  if (hit) return hit;

  const canvas = document.createElement("canvas");
  canvas.width = size;
  canvas.height = size;
  const ctx = canvas.getContext("2d");
  if (!ctx) {
    const empty = new THREE.CanvasTexture(canvas);
    cache.set(key, empty);
    return empty;
  }

  const { r, g, b } = parseHex(color);
  const c = size / 2;
  const grad = ctx.createRadialGradient(c, c, 0, c, c, c);
  const rim = Math.min(0.95, midStop + 0.2 + feather * 0.35);
  grad.addColorStop(0, `rgba(${r},${g},${b},${centerAlpha})`);
  grad.addColorStop(
    Math.min(0.22, midStop * 0.55),
    `rgba(${r},${g},${b},${centerAlpha * 0.72})`,
  );
  grad.addColorStop(midStop, `rgba(${r},${g},${b},${centerAlpha * 0.38})`);
  grad.addColorStop(rim, `rgba(${r},${g},${b},${centerAlpha * 0.1})`);
  grad.addColorStop(1, `rgba(${r},${g},${b},0)`);

  ctx.clearRect(0, 0, size, size);
  ctx.fillStyle = grad;
  ctx.fillRect(0, 0, size, size);

  const tex = new THREE.CanvasTexture(canvas);
  tex.colorSpace = THREE.SRGBColorSpace;
  tex.needsUpdate = true;
  cache.set(key, tex);
  return tex;
}

export function useRadialGlow(
  color: string,
  opts?: RadialGlowOpts,
): THREE.CanvasTexture {
  const size = opts?.size ?? 160;
  const centerAlpha = opts?.centerAlpha ?? 0.5;
  const midStop = opts?.midStop ?? 0.32;
  const feather = opts?.feather ?? 0.55;
  return useMemo(
    () => getRadialGlowTexture(color, { size, centerAlpha, midStop, feather }),
    [color, size, centerAlpha, midStop, feather],
  );
}
