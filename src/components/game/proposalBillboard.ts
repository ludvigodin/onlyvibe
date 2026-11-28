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
    .filter((line) => !line.startsWith("#") && !line.startsWith("**Paths:**"))
    .join(" ")
    .replace(/\s+/g, " ")
    .trim()
    .slice(0, 80);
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

  if (!showPreview) {
    return { subtitle: statusLabel };
  }

  if (preview) {
    const previewStatus = preview.status as CodeProposalObject["status"];
    const parts = [proposalStatusVisual(previewStatus).label];
    const path = preview.path || object.path;
    if (path) parts.push(path);
    if (preview.addedLines > 0 || preview.removedLines > 0) {
      parts.push(`+${preview.addedLines}/-${preview.removedLines}`);
    }
    const detail =
      extractPlanSnippet(preview.diff) ||
      extractBodySnippet(preview.diff) ||
      preview.summary.slice(0, 56);
    return {
      subtitle: parts.join(" · "),
      detail: detail || undefined,
    };
  }

  const path = object.path?.trim();
  if (path) {
    return { subtitle: `${statusLabel} · ${path}` };
  }
  return { subtitle: `${statusLabel} · ${object.summary.slice(0, 48)}` };
}