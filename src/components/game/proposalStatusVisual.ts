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
        color: "#1a6fa0",
        accent: "#5eb0e0",
        label: "ready",
        bob: 0.09,
        spin: 0.15,
        opacity: 1,
        emissive: 0.24,
      };
    case "queued":
      return {
        color: "#2f5a7a",
        accent: "#6a9ab8",
        label: "queued",
        bob: 0.04,
        spin: 0.12,
        opacity: 0.95,
        emissive: 0.14,
      };
    case "discussing":
      return {
        color: "#5a2f9e",
        accent: "#a078e0",
        label: "discussing",
        bob: 0.06,
        spin: 0.28,
        opacity: 1,
        emissive: 0.2,
      };
    case "implementing":
      return {
        color: "#c45e0a",
        accent: "#f0a040",
        label: "implementing",
        bob: 0.05,
        spin: 0.4,
        opacity: 1,
        emissive: 0.18,
      };
    case "applying":
      return {
        color: "#a87010",
        accent: "#e0b040",
        label: "applying",
        bob: 0.04,
        spin: 0.22,
        opacity: 1,
        emissive: 0.14,
      };
    case "failed":
      return {
        color: "#b02020",
        accent: "#e06060",
        label: "failed",
        bob: 0.01,
        spin: 0.05,
        opacity: 0.95,
        emissive: 0.1,
      };
    case "done":
      return {
        color: "#2a7a38",
        accent: "#60c070",
        label: "done",
        bob: 0.03,
        spin: 0.08,
        opacity: 0.95,
        emissive: 0.12,
      };
    case "stale":
      return {
        color: "#4a5560",
        accent: "#8a96a0",
        label: "stale",
        bob: 0.02,
        spin: 0.05,
        opacity: 0.75,
        emissive: 0.08,
      };
    default:
      return {
        color: "#4a5560",
        accent: "#8a96a0",
        label: status,
        bob: 0.03,
        spin: 0.1,
        opacity: 0.75,
        emissive: 0.08,
      };
  }
}
