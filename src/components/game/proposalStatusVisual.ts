import type { CodeProposalObject } from "../../types/game";

export type ProposalStatusVisual = {
  color: string;
  accent: string;
  label: string;
  opacity: number;
};

export function proposalStatusVisual(
  status: CodeProposalObject["status"],
): ProposalStatusVisual {
  switch (status) {
    case "ready":
      return {
        color: "#1a6fa0",
        accent: "#5eb0e0",
        label: "ready",
        opacity: 1,
      };
    case "queued":
      return {
        color: "#2f5a7a",
        accent: "#6a9ab8",
        label: "queued",
        opacity: 0.95,
      };
    case "discussing":
      return {
        color: "#5a2f9e",
        accent: "#a078e0",
        label: "discussing",
        opacity: 1,
      };
    case "implementing":
      return {
        color: "#c45e0a",
        accent: "#f0a040",
        label: "implementing",
        opacity: 1,
      };
    case "applying":
      return {
        color: "#a87010",
        accent: "#e0b040",
        label: "applying",
        opacity: 1,
      };
    case "failed":
      return {
        color: "#b02020",
        accent: "#e06060",
        label: "failed",
        opacity: 0.95,
      };
    case "done":
      return {
        color: "#2a7a38",
        accent: "#60c070",
        label: "done",
        opacity: 0.95,
      };
    case "stale":
      return {
        color: "#4a5560",
        accent: "#8a96a0",
        label: "stale",
        opacity: 0.75,
      };
    default:
      return {
        color: "#4a5560",
        accent: "#8a96a0",
        label: status,
        opacity: 0.75,
      };
  }
}
