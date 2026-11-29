import type { Vec2 } from "../sim/camera";

const FONT_PX = 15;
const LINE_HEIGHT = 1.4;
const PREFERRED_WIDTH = 200;
const PADDING = 24;

/** Measure wrapped title into ellipse semi-axes (world units). */
export function measureProposalAxes(text: string, worldPx = 48): Vec2 {
  const lines = wrapByWidth(text, PREFERRED_WIDTH, FONT_PX);
  const lineCount = Math.max(1, lines.length);
  const maxLine = lines.reduce(
    (m, l) => Math.max(m, measureWidth(l, FONT_PX)),
    40,
  );
  const hx = (maxLine * 0.5 + PADDING) / worldPx;
  const hy = (lineCount * FONT_PX * LINE_HEIGHT * 0.5 + PADDING) / worldPx;
  // Ellipse covering rectangle corners: sqrt(2) * half-extents, plus margin
  const margin = 1.15;
  return {
    x: Math.SQRT2 * hx * margin,
    y: Math.SQRT2 * hy * margin,
  };
}

export function wrapByWidth(
  text: string,
  maxWidth: number,
  fontPx: number,
): string[] {
  const words = text.replace(/\s+/g, " ").trim().split(" ").filter(Boolean);
  if (words.length === 0) return [];
  const lines: string[] = [];
  let cur = "";
  for (const w of words) {
    const next = cur ? `${cur} ${w}` : w;
    if (measureWidth(next, fontPx) <= maxWidth || !cur) {
      cur = next;
    } else {
      lines.push(cur);
      cur = w;
    }
  }
  if (cur) lines.push(cur);
  // Soft-cap lines for readability
  if (lines.length > 5) {
    const head = lines.slice(0, 4);
    head.push(lines.slice(4).join(" "));
    return head;
  }
  return lines;
}

function measureWidth(s: string, fontPx: number): number {
  // Approximate without DOM: avg glyph ~0.55em for UI sans
  return s.length * fontPx * 0.55;
}

export function wrapLabelLines(text: string, maxLines = 4): string {
  const lines = wrapByWidth(text, PREFERRED_WIDTH, FONT_PX);
  return lines.slice(0, maxLines).join("\n");
}
