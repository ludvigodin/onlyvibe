import { useGameStore } from "../../stores/gameStore";

export function HUD() {
  const score = useGameStore((s) => s.score);
  const distance = useGameStore((s) => s.distance);
  const pendingCount = useGameStore((s) => s.pendingCount);
  const branch = useGameStore((s) => s.branch);
  const repoPath = useGameStore((s) => s.repoPath);
  const error = useGameStore((s) => s.error);
  const lastCommitHash = useGameStore((s) => s.lastCommitHash);
  const clearError = useGameStore((s) => s.clearError);
  const returnToStart = useGameStore((s) => s.returnToStart);

  const repoName = repoPath.split(/[/\\]/).filter(Boolean).pop() ?? repoPath;

  return (
    <div className="hud">
      <div className="hud-top">
        <div className="hud-brand">Walkvibe</div>
        <button type="button" className="hud-link" onClick={returnToStart}>
          Leave walk
        </button>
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
          <span className="label">Pending</span>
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
      <div className="hud-hint">WASD / arrows to walk · approach text to collect · Commit to save</div>
      {lastCommitHash && (
        <div className="hud-success">Committed {lastCommitHash.slice(0, 8)}</div>
      )}
      {error && (
        <div className="hud-error" role="alert">
          <span>{error}</span>
          <button type="button" onClick={clearError}>
            Dismiss
          </button>
        </div>
      )}
    </div>
  );
}
