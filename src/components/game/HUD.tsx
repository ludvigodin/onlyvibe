import { useEffect, useMemo, useRef, useState } from "react";
import { type BoardMessage, getBoardFeed } from "../../services/tauri";
import { useGameStore } from "../../stores/gameStore";
import type { CodeProposalObject, WorldObject } from "../../types/game";

function useBoardFeed(limit: number) {
  const sessionId = useGameStore((s) => s.sessionId);
  const refreshEpoch = useGameStore((s) => s.refreshEpoch);
  const feedPollEpoch = useGameStore((s) => s.feedPollEpoch);
  const mutating = useGameStore((s) => s.mutating);
  const [msgs, setMsgs] = useState<BoardMessage[]>([]);

  // refreshEpoch / feedPollEpoch: re-pull when store invalidates the feed.
  // biome-ignore lint/correctness/useExhaustiveDependencies: epoch triggers
  useEffect(() => {
    if (!sessionId) return;
    let cancelled = false;
    const pull = () => {
      void getBoardFeed(sessionId, limit).then((rows) => {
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
  }, [sessionId, mutating, limit, refreshEpoch, feedPollEpoch]);

  return msgs;
}

function formatFeedTime(ts: number): string {
  const ms = ts < 1_000_000_000_000 ? ts * 1000 : ts;
  try {
    return new Date(ms).toLocaleTimeString(undefined, {
      hour: "2-digit",
      minute: "2-digit",
      second: "2-digit",
    });
  } catch {
    return "";
  }
}

function DebugLogPanel({ onClose }: { onClose: () => void }) {
  const msgs = useBoardFeed(200);
  const generationStatus = useGameStore((s) => s.generationStatus);
  const recoveryStatus = useGameStore((s) => s.recoveryStatus);
  const mutating = useGameStore((s) => s.mutating);
  const error = useGameStore((s) => s.error);
  const lastAppliedTitle = useGameStore((s) => s.lastAppliedTitle);
  const workspaceRevision = useGameStore((s) => s.workspaceRevision);
  const objects = useGameStore((s) => s.objects);
  const listRef = useRef<HTMLDivElement>(null);

  // biome-ignore lint/correctness/useExhaustiveDependencies: scroll on new msgs
  useEffect(() => {
    const el = listRef.current;
    if (!el) return;
    el.scrollTop = el.scrollHeight;
  }, [msgs.length]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  return (
    <div className="hud-debug" role="dialog" aria-label="Debug agent log">
      <div className="hud-debug-header">
        <strong>Agent log</strong>
        <span className="hud-debug-meta">
          {msgs.length} msgs · rev {workspaceRevision}
          {mutating ? ` · ${mutatingStatusLabel(objects)}` : ""}
        </span>
        <button type="button" className="hud-link" onClick={onClose}>
          Close
        </button>
      </div>
      <div className="hud-debug-state">
        {generationStatus && <span>gen: {generationStatus}</span>}
        {recoveryStatus && (
          <span className="warn">recovery: {recoveryStatus}</span>
        )}
        {lastAppliedTitle && <span>last: {lastAppliedTitle}</span>}
        {error && <span className="warn">error: {error}</span>}
        {!generationStatus &&
          !recoveryStatus &&
          !lastAppliedTitle &&
          !error && <span>No walk status flags</span>}
      </div>
      <div className="hud-debug-list" ref={listRef}>
        {msgs.length === 0 ? (
          <div className="hud-debug-empty">
            No board messages yet — collect an idea to run the council.
          </div>
        ) : (
          msgs.map((m) => (
            <div key={m.id} className="hud-debug-line">
              <span className="hud-debug-ts">{formatFeedTime(m.ts)}</span>
              <span className="hud-feed-agent">{m.agent}</span>
              <span className="hud-feed-ch">#{m.channel}</span>
              <span className="hud-debug-text">{m.text}</span>
            </div>
          ))
        )}
      </div>
    </div>
  );
}

function isHeadMovedMessage(text: string): boolean {
  return text.includes("HEAD changed outside OnlyVibe");
}

/** The queue is waiting on a Git commit, which Retry attempts again. */
function isCommitRecovery(text: string): boolean {
  return /^(git |pending )?commit\b/i.test(text);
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
    <section className="hud-recover" aria-label="Failed collect recovery">
      <div className="hud-recover-title">Collect failed: {proposal.text}</div>
      {(proposal.effort || proposal.path) && (
        <p className="hud-recover-reason">
          {[proposal.effort, proposal.path].filter(Boolean).join(" · ")}
        </p>
      )}
      {proposal.failReason && (
        <p className="hud-recover-reason">{proposal.failReason}</p>
      )}
      <p className="hud-recover-hint">
        Agents may have left edits in the repo. Discard restores the files in
        the plan and deletes any new ones, then retry lets you walk in again.
      </p>
      <div className="hud-recover-actions">
        <button type="button" disabled={mutating} onClick={onDiscard}>
          Discard agent edits
        </button>
        <button type="button" disabled={mutating} onClick={onRetry}>
          Retry collect
        </button>
      </div>
    </section>
  );
}

function formatGenerationStatus(status: string): string {
  if (status === "needs_openai_key") {
    return "Connect an OpenAI key (Leave → Connect) to spawn ideas";
  }
  if (status === "needs_opencode") {
    return "Install OpenCode (~/.opencode/bin), Leave → setup, or set ONLYVIBE_OPENCODE";
  }
  if (status === "generating") return "Generating ideas…";
  if (status === "ready") return "Ideas ready";
  if (status === "paused") return "Generation paused";
  if (status.startsWith("error:")) {
    const detail = status.slice("error:".length).trim();
    if (isHeadMovedMessage(detail)) {
      return "HEAD moved outside OnlyVibe. Continue on current commit if clean, or leave.";
    }
    if (
      detail.includes("Unsafe Git state") ||
      detail.includes("unexpected change")
    ) {
      return `Git blocked: ${detail}. Commit or restore, then Retry.`;
    }
    if (detail.includes("no approved source files")) {
      return "No editable source files found yet";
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

function activeAgentWork(objects: WorldObject[]): CodeProposalObject[] {
  return objects.filter(
    (o): o is CodeProposalObject =>
      o.type === "proposal" &&
      (o.status === "queued" ||
        o.status === "discussing" ||
        o.status === "implementing" ||
        o.status === "applying"),
  );
}

function ActiveAgentsStrip({ items }: { items: CodeProposalObject[] }) {
  if (!items.length) return null;
  const waiting = items.filter(
    (o) => o.status === "queued" || o.status === "applying",
  ).length;
  const running = items.length - waiting;
  return (
    <section className="hud-agents" aria-label="Agents currently working">
      <div className="hud-agents-title">
        {running > 0 ? "Agents working" : "Agent queue"}
        {waiting > 0 ? ` · ${waiting} queued` : ""}
      </div>
      {items.map((o) => (
        <div key={o.id} className={`hud-agents-row status-${o.status}`}>
          <span className="hud-agents-phase">
            {o.status === "applying" ? "queuing" : o.status}
          </span>
          <span className="hud-agents-name">{o.text}</span>
        </div>
      ))}
    </section>
  );
}

const HINT_HIDE_MS = 10000;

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
  const [debugOpen, setDebugOpen] = useState(false);
  const [hintVisible, setHintVisible] = useState(true);

  const repoName = repoPath.split(/[/\\]/).filter(Boolean).pop() ?? repoPath;
  const repoLabel = `${repoName}@${branch}`;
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
  const busyAgents = useMemo(() => activeAgentWork(objects), [objects]);
  const headMoved =
    (error != null && isHeadMovedMessage(error)) ||
    (generationStatus != null && isHeadMovedMessage(generationStatus));
  const showRetry =
    (recoveryStatus != null && isCommitRecovery(recoveryStatus)) ||
    (generationStatus != null &&
      generationStatus !== "paused" &&
      generationStatus !== "ready");
  const flowPct = Math.min(
    100,
    (walkSpeed / Math.max(0.1, maxWalkSpeed)) * 100,
  );

  useEffect(() => {
    if (!lastCommitHash) return;
    const id = window.setTimeout(() => clearLastCommit(), 4000);
    return () => window.clearTimeout(id);
  }, [lastCommitHash, clearLastCommit]);

  useEffect(() => {
    const id = window.setTimeout(() => setHintVisible(false), HINT_HIDE_MS);
    return () => window.clearTimeout(id);
  }, []);

  return (
    <div className="hud">
      <div className="hud-corner hud-top-left">
        <div className="hud-identity">
          <div className="hud-brand">OnlyVibe</div>
          <div className="hud-repo-chip" title={repoLabel}>
            {repoLabel}
          </div>
          <section className="hud-metrics" aria-label="Walk metrics">
            <span>
              <em>Score</em> {score}
            </span>
            <span>
              <em>Dist</em> {distance.toFixed(0)}m
            </span>
            <span>
              <em>Pending</em> {pendingCount}
            </span>
          </section>
        </div>
      </div>

      <div className="hud-corner hud-top-right">
        <div className="hud-actions">
          <button
            type="button"
            className="hud-link"
            disabled={mutating}
            onClick={() => void setPaused(!codingPaused)}
          >
            {codingPaused ? "Resume" : "Pause"}
          </button>
          {headMoved && (
            <button
              type="button"
              className="hud-link"
              disabled={mutating || busy}
              onClick={() => void continueOnCurrentHead()}
            >
              Continue
            </button>
          )}
          {showRetry && (
            <button
              type="button"
              className="hud-link"
              disabled={mutating}
              onClick={() => void retryGeneration()}
            >
              Retry
            </button>
          )}
          <button
            type="button"
            className="hud-link"
            aria-pressed={debugOpen}
            onClick={() => setDebugOpen((v) => !v)}
          >
            {debugOpen ? "Hide log" : "Log"}
          </button>
          <button type="button" className="hud-link" onClick={returnToStart}>
            Leave
          </button>
        </div>
      </div>

      {debugOpen && <DebugLogPanel onClose={() => setDebugOpen(false)} />}

      <div className="hud-corner hud-bottom-left">
        {nearestFailed && (
          <FailedCollectPanel
            proposal={nearestFailed}
            mutating={mutating}
            onDiscard={() => void discardFailedEdits(nearestFailed.id)}
            onRetry={() => void retryFailedProposal(nearestFailed.id)}
          />
        )}
        <ActiveAgentsStrip items={busyAgents} />
        {(generationStatus ||
          recoveryStatus ||
          lastAppliedTitle ||
          mutating) && (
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
            {recoveryStatus && (
              <span className="warn">Recovery: {recoveryStatus}</span>
            )}
            {lastAppliedTitle && <span>Last: {lastAppliedTitle}</span>}
          </div>
        )}
        {lastCommitHash && (
          <div className="hud-success">
            Committed {lastCommitHash.slice(0, 8)}
          </div>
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
                Continue
              </button>
            )}
            <button type="button" onClick={clearError}>
              Dismiss
            </button>
          </div>
        )}
      </div>

      {hintVisible && (
        <div className="hud-corner hud-bottom-center">
          <div className="hud-hint">
            WASD / drag to travel · absorb a fix to apply · scroll to zoom ·
            Space pause
          </div>
        </div>
      )}

      <div className="hud-corner hud-bottom-right">
        <section className="hud-flow" aria-label="Flow meter">
          <div className="hud-flow-meter" aria-hidden>
            <div
              className="hud-flow-meter-fill"
              style={{ width: `${flowPct}%` }}
            />
          </div>
        </section>
      </div>
    </div>
  );
}
