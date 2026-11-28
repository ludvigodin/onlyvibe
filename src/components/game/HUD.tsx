import { useEffect, useMemo, useState } from "react";
import { getBoardFeed, type BoardMessage } from "../../services/tauri";
import type { CodeProposalObject } from "../../types/game";
import { useGameStore } from "../../stores/gameStore";
import type { WorldObject } from "../../types/game";

function AgentFeed() {
  const sessionId = useGameStore((s) => s.sessionId);
  const refreshEpoch = useGameStore((s) => s.refreshEpoch);
  const feedPollEpoch = useGameStore((s) => s.feedPollEpoch);
  const mutating = useGameStore((s) => s.mutating);
  const [msgs, setMsgs] = useState<BoardMessage[]>([]);

  useEffect(() => {
    if (!sessionId) return;
    let cancelled = false;
    const pull = () => {
      void getBoardFeed(sessionId, 12).then((rows) => {
        if (!cancelled) setMsgs(rows);
      });
    };
    pull();
    const ms = mutating ? 800 : 2000;
    const id = window.setInterval(pull, ms);
    return () => {
      cancelled = true;
      window.clearInterval(id);
    };
  }, [sessionId, refreshEpoch, feedPollEpoch, mutating]);

  if (!msgs.length) return null;
  return (
    <div className="hud-feed" aria-label="Agent feed">
      {msgs.slice(-6).map((m) => (
        <div key={m.id} className="hud-feed-line">
          <span className="hud-feed-agent">{m.agent}</span>
          <span className="hud-feed-ch">#{m.channel}</span>
          <span>{m.text}</span>
        </div>
      ))}
    </div>
  );
}

function isHeadMovedMessage(text: string): boolean {
  return text.includes("HEAD changed outside OnlyVibe");
}

function FailedCollectPanel({
  proposal,
  onDiscard,
  onRetry,
  mutating,
}: {
  proposal: CodeProposalObject;
  onDiscard: () => void;
  onRetry: () => void;
  mutating: boolean;
}) {
  return (
    <div className="hud-recover" role="region" aria-label="Failed collect recovery">
      <div className="hud-recover-title">Collect failed: {proposal.text}</div>
      {proposal.failReason && (
        <p className="hud-recover-reason">{proposal.failReason}</p>
      )}
      <p className="hud-recover-hint">
        Agents may have left edits in the repo. Discard restores only the locked plan paths,
        then retry lets you walk in again.
      </p>
      <div className="hud-recover-actions">
        <button type="button" disabled={mutating} onClick={onDiscard}>
          Discard agent edits
        </button>
        <button type="button" disabled={mutating} onClick={onRetry}>
          Retry collect
        </button>
      </div>
    </div>
  );
}

function formatGenerationStatus(status: string): string {
  if (status === "needs_openai_key") {
    return "Connect an OpenAI key (Leave walk → Connect) to spawn ideas around you";
  }
  if (status === "needs_opencode") {
    return "Install the OpenCode CLI (Leave walk → setup) or set ONLYVIBE_OPENCODE before walking into ideas";
  }
  if (status === "generating") return "Generating ideas…";
  if (status === "ready") return "Ideas ready";
  if (status === "paused") return "Generation paused";
  if (status.startsWith("error:")) {
    const detail = status.slice("error:".length).trim();
    if (isHeadMovedMessage(detail)) {
      return "HEAD moved outside OnlyVibe. Continue on the current commit if the tree is clean, or leave and start a new walk.";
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

function mutatingStatusLabel(objects: WorldObject[]): string {
  const active = objects.find(
    (o) =>
      o.type === "proposal" &&
      (o.status === "discussing" ||
        o.status === "implementing" ||
        o.status === "applying"),
  );
  if (!active) return "Agents working…";
  if (active.status === "discussing") return "Council reviewing…";
  if (active.status === "implementing") return "OpenCode implementing…";
  return "Agents working…";
}

export function HUD() {
  const score = useGameStore((s) => s.score);
  const distance = useGameStore((s) => s.distance);
  const pendingCount = useGameStore((s) => s.pendingCount);
  const walkSpeed = useGameStore((s) => s.walkSpeed);
  const maxWalkSpeed = useGameStore((s) => s.constants.speed);
  const branch = useGameStore((s) => s.branch);
  const repoPath = useGameStore((s) => s.repoPath);
  const error = useGameStore((s) => s.error);
  const lastCommitHash = useGameStore((s) => s.lastCommitHash);
  const generationStatus = useGameStore((s) => s.generationStatus);
  const recoveryStatus = useGameStore((s) => s.recoveryStatus);
  const lastAppliedTitle = useGameStore((s) => s.lastAppliedTitle);
  const codingPaused = useGameStore((s) => s.codingPaused);
  const mutating = useGameStore((s) => s.mutating);
  const objects = useGameStore((s) => s.objects);
  const busy = useGameStore((s) => s.busy);
  const clearError = useGameStore((s) => s.clearError);
  const clearLastCommit = useGameStore((s) => s.clearLastCommit);
  const returnToStart = useGameStore((s) => s.returnToStart);
  const setPaused = useGameStore((s) => s.setPaused);
  const retryGeneration = useGameStore((s) => s.retryGeneration);
  const continueOnCurrentHead = useGameStore((s) => s.continueOnCurrentHead);
  const position = useGameStore((s) => s.position);
  const interactionRadius = useGameStore((s) => s.constants.interactionRadius);
  const retryFailedProposal = useGameStore((s) => s.retryFailedProposal);
  const discardFailedEdits = useGameStore((s) => s.discardFailedEdits);

  const repoName = repoPath.split(/[/\\]/).filter(Boolean).pop() ?? repoPath;
  const nearestFailed = useMemo(() => {
    let best: { obj: CodeProposalObject; dist: number } | null = null;
    for (const obj of objects) {
      if (obj.type !== "proposal" || obj.status !== "failed") continue;
      const dx = obj.position[0] - position[0];
      const dz = obj.position[2] - position[2];
      const dist = Math.hypot(dx, dz);
      if (dist > interactionRadius * 2.5) continue;
      if (!best || dist < best.dist) {
        best = { obj, dist };
      }
    }
    return best?.obj ?? null;
  }, [objects, position, interactionRadius]);
  const headMoved =
    (error != null && isHeadMovedMessage(error)) ||
    (generationStatus != null && isHeadMovedMessage(generationStatus));
  const speedMph = walkSpeed * 2.237;

  useEffect(() => {
    if (!lastCommitHash) return;
    const id = window.setTimeout(() => clearLastCommit(), 4000);
    return () => window.clearTimeout(id);
  }, [lastCommitHash, clearLastCommit]);

  return (
    <div className="hud">
      <div className="hud-corner hud-top-left">
        <div className="hud-brand">OnlyVibe</div>
        <div className="hud-panel hud-stats">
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
      </div>

      <div className="hud-corner hud-top-right">
        <div className="hud-panel hud-top-actions">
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

      <div className="hud-corner hud-bottom-left">
        {nearestFailed && (
          <FailedCollectPanel
            proposal={nearestFailed}
            mutating={mutating}
            onDiscard={() => void discardFailedEdits(nearestFailed.id)}
            onRetry={() => void retryFailedProposal(nearestFailed.id)}
          />
        )}
        <AgentFeed />
        {(generationStatus || recoveryStatus || lastAppliedTitle || mutating) && (
          <div className="hud-status">
            {mutating && <span>{mutatingStatusLabel(objects)}</span>}
            {generationStatus && (
              <span
                className={
                  generationStatus.startsWith("error:") ||
                  generationStatus === "needs_openai_key" ||
                  generationStatus === "needs_opencode"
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

      <div className="hud-corner hud-bottom-center">
        <div className="hud-hint">
          W/S move · A/D turn · Space jump · drag look · collect to plan/build/verify · Commit saves to
          local Git
        </div>
      </div>

      <div className="hud-corner hud-bottom-right">
        <div className="hud-panel hud-speed">
          <span className="label">Speed</span>
          <strong className="hud-speed-value">{speedMph.toFixed(0)}</strong>
          <span className="hud-speed-unit">mph</span>
          <div className="hud-speed-meter" aria-hidden>
            <div
              className="hud-speed-meter-fill"
              style={{
                width: `${Math.min(100, (walkSpeed / Math.max(0.1, maxWalkSpeed)) * 100)}%`,
              }}
            />
          </div>
        </div>
      </div>
    </div>
  );
}
