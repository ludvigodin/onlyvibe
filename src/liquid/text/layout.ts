/// <reference lib="es2022.intl" />

import type { Vec2 } from "../sim/camera";

export const PROPOSAL_FONT_FAMILY = "system-ui, sans-serif";
export const PROPOSAL_FONT_SIZE = 16;
export const PROPOSAL_FONT_WEIGHT = 600;
export const PROPOSAL_LINE_HEIGHT = 21;
const MAX_LINE_WIDTH = 208;

export type ProposalLayout = {
  lines: string[];
  width: number;
  height: number;
  axes: Vec2;
};

let context: CanvasRenderingContext2D | null | undefined;

function measureWidth(text: string): number {
  if (context === undefined && typeof document !== "undefined") {
    context = document.createElement("canvas").getContext("2d");
    if (context) {
      context.font = `${PROPOSAL_FONT_WEIGHT} ${PROPOSAL_FONT_SIZE}px ${PROPOSAL_FONT_FAMILY}`;
    }
  }
  return context?.measureText(text).width ?? Array.from(text).length * 9;
}

const graphemes =
  typeof Intl.Segmenter === "function"
    ? new Intl.Segmenter(undefined, { granularity: "grapheme" })
    : null;

function wrapTitle(
  words: string[],
  maxWidth: number,
  measure: (text: string) => number,
): string[] {
  const lines: string[] = [];
  let line = "";

  for (const word of words) {
    const next = line ? `${line} ${word}` : word;
    if (measure(next) <= maxWidth) {
      line = next;
      continue;
    }

    if (line) lines.push(line);
    if (measure(word) <= maxWidth) {
      line = word;
      continue;
    }

    line = "";
    // Paths, identifiers and unspaced sentences may need to wrap inside a word.
    const segments = graphemes
      ? Array.from(graphemes.segment(word), ({ segment }) => segment)
      : Array.from(word);
    for (const segment of segments) {
      if (line && measure(line + segment) > maxWidth) {
        lines.push(line);
        line = "";
      }
      line += segment;
    }
  }

  if (line) lines.push(line);
  return lines;
}

export function layoutProposal(
  text: string,
  worldPx: number,
  measure = measureWidth,
): ProposalLayout {
  const words = text.trim().split(/\s+/u).filter(Boolean);
  let lines = wrapTitle(words, MAX_LINE_WIDTH, measure);
  const widestWord = Math.ceil(Math.max(0, ...words.map(measure)));
  if (lines.length > 1 && widestWord <= MAX_LINE_WIDTH) {
    // Tighten the wrap without adding lines or splitting an intact word.
    let low = Math.max(widestWord, Math.floor(MAX_LINE_WIDTH * 0.73));
    let high = MAX_LINE_WIDTH;
    while (low < high) {
      const width = Math.floor((low + high) / 2);
      const candidate = wrapTitle(words, width, measure);
      if (candidate.length > lines.length) {
        low = width + 1;
      } else {
        lines = candidate;
        high = width;
      }
    }
  }
  const width = Math.ceil(Math.max(0, ...lines.map(measure)));
  const height = lines.length * PROPOSAL_LINE_HEIGHT;
  // Keep the text rectangle inside the curved shoulders, including while breathing.
  const axes = {
    x: Math.max(48, (width / 2 + 13) / 0.75) / worldPx,
    y: Math.max(32, (height / 2 + 10) / 0.75) / worldPx,
  };
  return { lines, width, height, axes };
}
