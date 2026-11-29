export type StyleId =
  | "flat"
  | "gradient"
  | "energy"
  | "glass"
  | "chrome"
  | "iridescent";

export type StylePreset = {
  id: StyleId;
  label: string;
  baseColor: [number, number, number, number];
  glow: number;
  roughness: number;
  metallic: number;
  opacity: number;
  refraction: number;
  /** Shader mode: 0 flat, 1 gradient, 2 energy, 3 glass, 4 chrome, 5 iridescent */
  mode: number;
  transitionMs: number;
};

export const STYLE_PRESETS: Record<StyleId, StylePreset> = {
  flat: {
    id: "flat",
    label: "Flat",
    baseColor: [0.2, 0.35, 0.45, 1],
    glow: 0,
    roughness: 0.8,
    metallic: 0,
    opacity: 1,
    refraction: 0,
    mode: 0,
    transitionMs: 400,
  },
  gradient: {
    id: "gradient",
    label: "Soft liquid",
    baseColor: [0.3, 0.63, 0.52, 1],
    glow: 0.15,
    roughness: 0.6,
    metallic: 0,
    opacity: 1,
    refraction: 0,
    mode: 1,
    transitionMs: 500,
  },
  energy: {
    id: "energy",
    label: "Energy",
    baseColor: [0.35, 0.55, 0.85, 1],
    glow: 0.7,
    roughness: 0.3,
    metallic: 0,
    opacity: 1,
    refraction: 0,
    mode: 2,
    transitionMs: 600,
  },
  glass: {
    id: "glass",
    label: "Glass",
    baseColor: [0.55, 0.7, 0.85, 0.55],
    glow: 0.25,
    roughness: 0.15,
    metallic: 0,
    opacity: 0.55,
    refraction: 0.35,
    mode: 3,
    transitionMs: 600,
  },
  chrome: {
    id: "chrome",
    label: "Chrome",
    baseColor: [0.75, 0.78, 0.82, 1],
    glow: 0.2,
    roughness: 0.12,
    metallic: 1,
    opacity: 1,
    refraction: 0,
    mode: 4,
    transitionMs: 600,
  },
  iridescent: {
    id: "iridescent",
    label: "Iridescent",
    baseColor: [0.55, 0.4, 0.75, 1],
    glow: 0.45,
    roughness: 0.25,
    metallic: 0.35,
    opacity: 1,
    refraction: 0.1,
    mode: 5,
    transitionMs: 700,
  },
};

export const STYLE_IDS = Object.keys(STYLE_PRESETS) as StyleId[];

const STORAGE_KEY = "onlyvibe.liquidStyle";

export function loadStoredStyle(): StyleId {
  try {
    const stored = localStorage.getItem(STORAGE_KEY);
    const style = STYLE_IDS.find((id) => id === stored);
    if (style) return style;
  } catch {
    /* ignore */
  }
  return "gradient";
}

export function storeStyle(id: StyleId) {
  try {
    localStorage.setItem(STORAGE_KEY, id);
  } catch {
    /* ignore */
  }
}

export function lerpPreset(
  a: StylePreset,
  b: StylePreset,
  t: number,
): StylePreset {
  const mix = (x: number, y: number) => x + (y - x) * t;
  return {
    id: t < 0.5 ? a.id : b.id,
    label: t < 0.5 ? a.label : b.label,
    baseColor: [
      mix(a.baseColor[0], b.baseColor[0]),
      mix(a.baseColor[1], b.baseColor[1]),
      mix(a.baseColor[2], b.baseColor[2]),
      mix(a.baseColor[3], b.baseColor[3]),
    ],
    glow: mix(a.glow, b.glow),
    roughness: mix(a.roughness, b.roughness),
    metallic: mix(a.metallic, b.metallic),
    opacity: mix(a.opacity, b.opacity),
    refraction: mix(a.refraction, b.refraction),
    mode: t < 0.5 ? a.mode : b.mode,
    transitionMs: b.transitionMs,
  };
}
