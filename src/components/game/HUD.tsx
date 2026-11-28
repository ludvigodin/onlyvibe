import { useEffect } from "react";
import { useGameStore } from "../../stores/gameStore";

function isHeadMovedMessage(text: string): boolean {
  return text.includes("HEAD changed outside Walkvibe");
}

function formatGenerationStatus(status: string): string {
  if (status === "needs_openai_key") {
    return "Connect an OpenAI key (Leave walk → Connect) to spawn ideas around you";
  }
  if (status === "generating") return "Generating ideas…";
  if (status === "ready") return "Ideas ready";
  if (status === "paused") return "Generation paused";
  if (status.startsWith("error:")) {
    const detail = status.slice("error:".length).trim();
    if (isHeadMovedMessage(detail)) {
      return "HEAD moved outside Walkvibe. Continue on the current commit if the tree is clean, or leave and start a new walk.";
    }
    if (detail.includes("Unsafe Git state") || detail.includes("unexpected change")) {
      return `Git blocked generation: ${detail}. Commit or restore local changes, then Retry.`;
    }
    if (detail.includes("no approved source files")) {
      return "No editable source files found in this repo yet";
    }
    return `Generation failed: ${detail}`;
  }
  return `Generation: ${status}`;
}

export function HUD() {
  const score = useGameStore((s) => s.score);
  const distance = useGameStore((s) => s.distance);
  const pendingCount = useGameStore((s) => s.pendingCount);
  const branch = useGameStore((s) => s.branch);
  const repoPath = useGameStore((s) => s.repoPath);
  const error = useGameStore((s) => s.error);
  const lastCommitHash = useGameStore((s) => s.lastCommitHash);
  const generationStatus = useGameStore((s) => s.generationStatus);
  const recoveryStatus = useGameStore((s) => s.recoveryStatus);
  const lastAppliedTitle = useGameStore((s) => s.lastAppliedTitle);
  const codingPaused = useGameStore((s) => s.codingPaused);
  const mutating = useGameStore((s) => s.mutating);
  const busy = useGameStore((s) => s.busy);
  const clearError = useGameStore((s) => s.clearError);
  const clearLastCommit = useGameStore((s) => s.clearLastCommit);
  const returnToStart = useGameStore((s) => s.returnToStart);
  const setPaused = useGameStore((s) => s.setPaused);
  const retryGeneration = useGameStore((s) => s.retryGeneration);
  const continueOnCurrentHead = useGameStore((s) => s.continueOnCurrentHead);

  const repoName = repoPath.split(/[/\\]/).filter(Boolean).pop() ?? repoPath;
  const headMoved =
    (error != null && isHeadMovedMessage(error)) ||
    (generationStatus != null && isHeadMovedMessage(generationStatus));

  useEffect(() => {
    if (!lastCommitHash) return;
    const id = window.setTimeout(() => clearLastCommit(), 4000);
    return () => window.clearTimeout(id);
  }, [lastCommitHash, clearLastCommit]);

  return (
    <div className="hud">
      <div className="hud-top">
        <div className="hud-brand">Walkvibe</div>
        <div className="hud-top-actions">
          <button
            type="button"
            className="hud-link"
            disabled={mutating}
            onClick={() => void setPaused(!codingPaused)}
          >
            {codingPaused ? "Resume generation" : "Pause generation"}
          </button>
          {headMoved && (
            <button
              type="button"
              className="hud-link"
              disabled={mutating || busy}
              onClick={() => void continueOnCurrentHead()}
            >
              Continue on current HEAD
            </button>
          )}
          {generationStatus && generationStatus !== "paused" && (
            <button
              type="button"
              className="hud-link"
              disabled={mutating}
              onClick={() => void retryGeneration()}
            >
              Retry generation
            </button>
          )}
          <button type="button" className="hud-link" onClick={returnToStart}>
            Leave walk
          </button>
        </div>
      </div>
      <div className="hud-stats">
        <div>
          <span className="label">Score</span>
          <strong>{score}</strong>
        </div>
        <div>
          <span className="label">Distance</span>
          <strong>{distance.toFixed(1)} m</strong>
        </div>
        <div>
          <span className="label">Uncommitted</span>
          <strong>{pendingCount}</strong>
        </div>
        <div className="hud-repo">
          <span className="label">Repo</span>
          <strong>
            {repoName}
            <span className="branch">@{branch}</span>
          </strong>
        </div>
      </div>
      <div className="hud-hint">
        WASD / arrows · walk into a proposal to apply its code · Commit saves to local Git
      </div>
      {(generationStatus || recoveryStatus || lastAppliedTitle || mutating) && (
        <div className="hud-status">
          {mutating && <span>Applying…</span>}
          {generationStatus && (
            <span
              className={
                generationStatus.startsWith("error:") ||
                generationStatus === "needs_openai_key"
                  ? "warn"
                  : undefined
              }
            >
              {formatGenerationStatus(generationStatus)}
            </span>
          )}
          {recoveryStatus && <span className="warn">Recovery: {recoveryStatus}</span>}
          {lastAppliedTitle && <span>Last applied: {lastAppliedTitle}</span>}
        </div>
      )}
      {lastCommitHash && (
        <div className="hud-success">Committed {lastCommitHash.slice(0, 8)}</div>
      )}
      {error && (
        <div className="hud-error" role="alert">
          <span>{error}</span>
          {headMoved && (
            <button
              type="button"
              disabled={mutating || busy}
              onClick={() => void continueOnCurrentHead()}
            >
              Continue on current HEAD
            </button>
          )}
          <button type="button" onClick={clearError}>
            Dismiss
          </button>
        </div>
      )}
    </div>
  );
}
