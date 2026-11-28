import type { CodeProposalObject } from "../../types/game";

export type ProposalStatusVisual = {
  color: string;
  accent: string;
  label: string;
  bob: number;
  spin: number;
  opacity: number;
  emissive: number;
};

export function proposalStatusVisual(
  status: CodeProposalObject["status"],
): ProposalStatusVisual {
  switch (status) {
    case "ready":
      return {
        color: "#3d7ea6",
        accent: "#9ec9e0",
        label: "ready",
        bob: 0.09,
        spin: 0.15,
        opacity: 1,
        emissive: 0.24,
      };
    case "queued":
      return {
        color: "#4a6d8c",
        accent: "#9eb6c9",
        label: "queued",
        bob: 0.04,
        spin: 0.12,
        opacity: 0.9,
        emissive: 0.14,
      };
    case "discussing":
      return {
        color: "#6b4fa8",
        accent: "#c9b8ec",
        label: "discussing",
        bob: 0.06,
        spin: 0.28,
        opacity: 1,
        emissive: 0.2,
      };
    case "implementing":
      return {
        color: "#c47a28",
        accent: "#f0c078",
        label: "implementing",
        bob: 0.05,
        spin: 0.4,
        opacity: 1,
        emissive: 0.18,
      };
    case "applying":
      return {
        color: "#b8862b",
        accent: "#e8c878",
        label: "applying",
        bob: 0.04,
        spin: 0.22,
        opacity: 1,
        emissive: 0.14,
      };
    case "failed":
      return {
        color: "#a84848",
        accent: "#e8a0a0",
        label: "failed",
        bob: 0.01,
        spin: 0.05,
        opacity: 0.72,
        emissive: 0.1,
      };
    case "done":
      return {
        color: "#5a8a62",
        accent: "#b0d8b8",
        label: "done",
        bob: 0.03,
        spin: 0.08,
        opacity: 0.85,
        emissive: 0.12,
      };
    case "stale":
      return {
        color: "#7a868f",
        accent: "#c5ccd1",
        label: "stale",
        bob: 0.02,
        spin: 0.05,
        opacity: 0.55,
        emissive: 0.08,
      };
    default:
      return {
        color: "#7a868f",
        accent: "#c5ccd1",
        label: status,
        bob: 0.03,
        spin: 0.1,
        opacity: 0.55,
        emissive: 0.08,
      };
  }
}