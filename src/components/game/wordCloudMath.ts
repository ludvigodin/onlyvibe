/** Eye height — camera hub and mean word band share this. */
export const EYE_HEIGHT = 1.15;

/** Stable vertical offset for word-cloud height (±~0.9 around eye). */
export function clientYJitter(id: string): number {
  let h = 0;
  for (let i = 0; i < id.length; i++) h = (h * 31 + id.charCodeAt(i)) | 0;
  const u = ((h >>> 0) % 1000) / 1000;
  return (u - 0.5) * 1.8;
}

/** World Y for a proposal title — used by render, aim, and collect. */
export function wordWorldY(id: string): number {
  return EYE_HEIGHT + clientYJitter(id);
}
