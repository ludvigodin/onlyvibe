import type { CodeProposalObject, ProposalPreview } from "../../types/game";
import { proposalStatusVisual } from "./proposalStatusVisual";

function extractPlanSnippet(diff: string): string {
  const marker = "## Agreed plan\n";
  const idx = diff.indexOf(marker);
  if (idx === -1) return "";
  const body = diff.slice(idx + marker.length).trim();
  const first = body
    .split("\n")
    .map((line) => line.trim())
    .find(Boolean);
  return first?.slice(0, 72) ?? "";
}

function extractBodySnippet(diff: string): string {
  return diff
    .split("\n")
    .filter(
      (line) =>
        !line.startsWith("#") &&
        !line.startsWith("**Paths:**") &&
        !line.startsWith("**Effort:**") &&
        !line.startsWith("**Why:**"),
    )
    .join(" ")
    .replace(/\s+/g, " ")
    .trim()
    .slice(0, 80);
}

function extractWhySnippet(diff: string): string {
  const marker = "**Why:** ";
  const line = diff
    .split("\n")
    .map((l) => l.trim())
    .find((l) => l.startsWith(marker));
  return line?.slice(marker.length).slice(0, 72) ?? "";
}

export function formatProposalBillboard(
  object: CodeProposalObject,
  showPreview: boolean,
  preview: ProposalPreview | null,
): { subtitle: string; detail?: string } {
  if (object.status === "failed") {
    return {
      subtitle: "failed · walk closer for recovery",
      detail: object.failReason?.slice(0, 72) || undefined,
    };
  }

  const statusLabel = proposalStatusVisual(object.status).label;
  const effort = (object.effort || "").trim().toUpperCase();
  const effortTag = effort === "S" || effort === "M" ? effort : "";

  if (!showPreview) {
    return { subtitle: statusLabel };
  }

  if (preview) {
    const previewStatus = preview.status as CodeProposalObject["status"];
    const parts = [proposalStatusVisual(previewStatus).label];
    if (effortTag) parts.push(effortTag);
    const path = preview.path || object.path;
    if (path) parts.push(path);
    if (preview.addedLines > 0 || preview.removedLines > 0) {
      parts.push(`+${preview.addedLines}/-${preview.removedLines}`);
    }
    const detail =
      extractPlanSnippet(preview.diff) ||
      extractWhySnippet(preview.diff) ||
      object.why?.slice(0, 56) ||
      extractBodySnippet(preview.diff) ||
      preview.summary.slice(0, 56);
    return {
      subtitle: parts.join(" · "),
      detail: detail || undefined,
    };
  }

  const parts = [statusLabel];
  if (effortTag) parts.push(effortTag);
  const path = object.path?.trim();
  if (path) {
    parts.push(path);
  } else if (object.summary) {
    parts.push(object.summary.slice(0, 48));
  }
  const detail = object.why?.trim().slice(0, 56) || undefined;
  return { subtitle: parts.join(" · "), detail };
}
