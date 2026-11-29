/**
 * Break a label into short centered lines that fill a circular orb
 * (middle lines a bit longer, outer lines shorter).
 */
export function wrapOrbLabel(text: string, maxLines = 4): string {
  const words = text
    .replace(/\s+/g, " ")
    .trim()
    .split(" ")
    .filter(Boolean);
  if (words.length === 0) return "";

  if (words.length === 1) {
    const w = words[0];
    if (w.length <= 11) return w;
    const parts: string[] = [];
    const chunk = Math.ceil(w.length / Math.min(maxLines, Math.ceil(w.length / 10)));
    for (let i = 0; i < w.length; i += chunk) {
      parts.push(w.slice(i, i + chunk));
    }
    return parts.join("\n");
  }

  const total =
    words.reduce((n, w) => n + w.length, 0) + Math.max(0, words.length - 1);
  const lineCount = Math.min(
    maxLines,
    Math.max(2, Math.round(Math.sqrt(total / 3.2))),
  );
  const target = Math.ceil(total / lineCount);

  const capacities: number[] = [];
  for (let i = 0; i < lineCount; i++) {
    const t = lineCount === 1 ? 0.5 : i / (lineCount - 1);
    const fromMid = Math.abs(t - 0.5) * 2;
    const chord = Math.sqrt(Math.max(0.2, 1 - fromMid * fromMid));
    capacities.push(Math.max(6, Math.round(target * (0.7 + 0.45 * chord))));
  }

  const lines: string[] = [];
  let wi = 0;
  for (let li = 0; li < lineCount && wi < words.length; li++) {
    const isLast = li === lineCount - 1;
    const cap = capacities[li];
    const chunk: string[] = [];
    let len = 0;
    while (wi < words.length) {
      const w = words[wi];
      const next = len === 0 ? w.length : len + 1 + w.length;
      if (!isLast && chunk.length > 0 && next > cap) break;
      chunk.push(w);
      len = next;
      wi++;
      if (!isLast && len >= cap) break;
    }
    if (chunk.length) lines.push(chunk.join(" "));
  }

  if (wi < words.length) {
    const rest = words.slice(wi).join(" ");
    if (lines.length === 0) lines.push(rest);
    else lines[lines.length - 1] = `${lines[lines.length - 1]} ${rest}`;
  }

  return lines.join("\n");
}
