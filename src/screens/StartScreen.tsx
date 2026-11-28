import { useEffect, useState } from "react";
import { checkGit, pickRepositoryDirectory } from "../services/tauri";
import { useGameStore } from "../stores/gameStore";

export function StartScreen() {
  const repository = useGameStore((s) => s.repository);
  const busy = useGameStore((s) => s.busy);
  const error = useGameStore((s) => s.error);
  const registerRepository = useGameStore((s) => s.registerRepository);
  const startWalk = useGameStore((s) => s.startWalk);
  const resumeWalk = useGameStore((s) => s.resumeWalk);
  const clearError = useGameStore((s) => s.clearError);

  const [gitVersion, setGitVersion] = useState<string | null>(null);
  const [gitError, setGitError] = useState<string | null>(null);
  const [seed, setSeed] = useState("walk");
  const [step, setStep] = useState<"pick" | "seed">(repository ? "seed" : "pick");

  useEffect(() => {
    if (repository) setStep("seed");
  }, [repository]);

  useEffect(() => {
    void checkGit()
      .then((v) => {
        setGitVersion(v);
        setGitError(null);
      })
      .catch((e) => {
        setGitVersion(null);
        setGitError(e instanceof Error ? e.message : String(e));
      });
  }, []);

  const onPick = async () => {
    clearError();
    const path = await pickRepositoryDirectory();
    if (!path) return;
    try {
      await registerRepository(path);
      setStep("seed");
    } catch {
      // store surfaces error
    }
  };

  return (
    <div className="start-screen">
      <div className="start-atmosphere" aria-hidden />
      <main className="start-panel">
        <p className="eyebrow">Local-first · Offline-ready</p>
        <h1>Walkvibe</h1>
        <p className="lede">
          Walk a semantic landscape inside a local Git repository. Collect text,
          earn points, and commit your finds — without leaving your machine.
        </p>

        <div className="status-row">
          {gitVersion ? (
            <span className="ok">{gitVersion}</span>
          ) : (
            <span className="bad">{gitError ?? "Checking Git…"}</span>
          )}
        </div>

        {step === "pick" && (
          <section className="step">
            <h2>Select folder</h2>
            <p>
              Choose a local folder to explore. If it is not a Git repository yet,
              Walkvibe will initialize one for you.
            </p>
            <button type="button" disabled={busy || !gitVersion} onClick={() => void onPick()}>
              Open folder…
            </button>
          </section>
        )}

        {step === "seed" && repository && (
          <section className="step">
            <h2>Begin a walk</h2>
            <p className="repo-path">{repository.path}</p>
            <p className="repo-meta">
              Branch <strong>{repository.branch}</strong>
              {repository.initialized && <span> · Git repository initialized here</span>}
              {repository.status.hasStagedChanges && (
                <span className="warn"> · staged changes present — Commit will be blocked</span>
              )}
            </p>
            <p>Enter a starting word or sentence, or resume a previous walk.</p>
            <input
              value={seed}
              onChange={(e) => setSeed(e.target.value)}
              placeholder="seed word or sentence"
              maxLength={80}
            />
            <div className="row">
              <button type="button" className="ghost" onClick={() => setStep("pick")}>
                Back
              </button>
              <button
                type="button"
                disabled={busy || !seed.trim()}
                onClick={() => void startWalk(seed.trim())}
              >
                Start walking
              </button>
            </div>

            {repository.walks.length > 0 && (
              <div className="resume-list">
                <h3>Resume</h3>
                {repository.walks.map((walk) => (
                  <button
                    key={walk.id}
                    type="button"
                    className="resume-item"
                    disabled={busy}
                    onClick={() => void resumeWalk(walk.id)}
                  >
                    <span>{walk.seed}</span>
                    <span>
                      {walk.score} pts · {walk.distance.toFixed(0)} m
                    </span>
                  </button>
                ))}
              </div>
            )}
          </section>
        )}

        {error && (
          <div className="banner-error" role="alert">
            {error}
          </div>
        )}
      </main>
    </div>
  );
}
