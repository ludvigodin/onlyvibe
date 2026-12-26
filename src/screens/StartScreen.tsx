import { useEffect, useMemo, useState } from "react";
import {
  checkGit,
  clearOpenAiKey,
  getOpenAiKeyStatus,
  getOpenCodePreflight,
  type OpenAiKeyStatus,
  type OpenCodePreflight,
  pickRepositoryDirectory,
  setOpenAiKey,
} from "../services/tauri";
import { useGameStore } from "../stores/gameStore";

type FlowStep =
  | "welcome"
  | "bootstrap"
  | "project"
  | "connect"
  | "permissions"
  | "intention";

function folderName(path: string): string {
  const parts = path.replace(/[/\\]+$/, "").split(/[/\\]/);
  return parts[parts.length - 1] || path;
}

/** Progress dots for the enrolled path (bootstrap is a side step before project). */
const STEPS: FlowStep[] = [
  "welcome",
  "project",
  "connect",
  "permissions",
  "intention",
];

export function StartScreen() {
  const repository = useGameStore((s) => s.repository);
  const busy = useGameStore((s) => s.busy);
  const error = useGameStore((s) => s.error);
  const registerRepository = useGameStore((s) => s.registerRepository);
  const probePath = useGameStore((s) => s.probePath);
  const bootstrapRepository = useGameStore((s) => s.bootstrapRepository);
  const startWalk = useGameStore((s) => s.startWalk);
  const resumeWalk = useGameStore((s) => s.resumeWalk);
  const clearError = useGameStore((s) => s.clearError);

  const [gitReady, setGitReady] = useState(false);
  const [gitError, setGitError] = useState<string | null>(null);
  const [seed, setSeed] = useState("Improve navigation");
  const [step, setStep] = useState<FlowStep>(
    repository ? "project" : "welcome",
  );
  const [consentUpload, setConsentUpload] = useState(false);
  const [consentApply, setConsentApply] = useState(false);
  const [consentCommit, setConsentCommit] = useState(false);
  const [openAiStatus, setOpenAiStatus] = useState<OpenAiKeyStatus>({
    configured: false,
  });
  const [openCodePreflight, setOpenCodePreflight] =
    useState<OpenCodePreflight | null>(null);
  const [apiKeyInput, setApiKeyInput] = useState("");
  const [keyBusy, setKeyBusy] = useState(false);
  const [keyMessage, setKeyMessage] = useState<string | null>(null);
  const [showResume, setShowResume] = useState(false);
  const [pendingPath, setPendingPath] = useState<string | null>(null);
  const [buildDescription, setBuildDescription] = useState("");

  const stepIndex = Math.max(
    0,
    STEPS.indexOf(step === "bootstrap" ? "welcome" : step),
  );

  useEffect(() => {
    if (repository && step === "welcome") setStep("project");
  }, [repository, step]);

  useEffect(() => {
    void checkGit()
      .then(() => {
        setGitReady(true);
        setGitError(null);
      })
      .catch((e) => {
        setGitReady(false);
        setGitError(e instanceof Error ? e.message : String(e));
      });
    void getOpenAiKeyStatus()
      .then(setOpenAiStatus)
      .catch(() => setOpenAiStatus({ configured: false }));
    void getOpenCodePreflight()
      .then(setOpenCodePreflight)
      .catch(() =>
        setOpenCodePreflight({ fixtureMode: false, available: false }),
      );
  }, []);

  const projectLabel = useMemo(
    () => (repository ? folderName(repository.path) : null),
    [repository],
  );

  const pendingLabel = useMemo(
    () => (pendingPath ? folderName(pendingPath) : null),
    [pendingPath],
  );

  const onPick = async () => {
    clearError();
    const path = await pickRepositoryDirectory();
    if (!path) return;
    try {
      const probe = await probePath(path);
      if (probe.status === "bootstrap") {
        setPendingPath(probe.path);
        setBuildDescription("");
        setConsentUpload(false);
        setConsentApply(false);
        setConsentCommit(false);
        setShowResume(false);
        setStep("bootstrap");
        return;
      }
      if (probe.status === "ready") {
        await registerRepository(probe.path);
        setPendingPath(null);
        setConsentUpload(false);
        setConsentApply(false);
        setConsentCommit(false);
        setShowResume(false);
        setStep("project");
        return;
      }
      // rejected: store already surfaces error
    } catch {
      // store surfaces error
    }
  };

  const onBootstrap = async () => {
    if (!pendingPath) return;
    const description = buildDescription.trim();
    if (!description) return;
    clearError();
    try {
      await bootstrapRepository(pendingPath, description);
      setSeed(description.slice(0, 80));
      setPendingPath(null);
      setStep("connect");
    } catch {
      // store surfaces error
    }
  };

  const onSaveKey = async () => {
    setKeyBusy(true);
    setKeyMessage(null);
    try {
      const status = await setOpenAiKey(apiKeyInput.trim());
      setOpenAiStatus(status);
      setApiKeyInput("");
      setKeyMessage("Connected. Your key stays on this device.");
    } catch (e) {
      setKeyMessage(e instanceof Error ? e.message : String(e));
    } finally {
      setKeyBusy(false);
    }
  };

  const onClearKey = async () => {
    setKeyBusy(true);
    setKeyMessage(null);
    try {
      const status = await clearOpenAiKey();
      setOpenAiStatus(status);
      setApiKeyInput("");
      setKeyMessage("Key removed.");
    } catch (e) {
      setKeyMessage(e instanceof Error ? e.message : String(e));
    } finally {
      setKeyBusy(false);
    }
  };

  const consented = consentUpload && consentApply && consentCommit;
  const canStart = !!seed.trim() && consented;
  const canBootstrap = !!pendingPath && !!buildDescription.trim();

  const goBack = () => {
    clearError();
    if (step === "bootstrap") {
      setPendingPath(null);
      setBuildDescription("");
      setStep("welcome");
      return;
    }
    const prev = STEPS[stepIndex - 1];
    if (prev) setStep(prev);
  };

  const goNextFromProject = () => {
    clearError();
    setStep("connect");
  };

  const showProgress = step !== "welcome" && step !== "bootstrap";

  return (
    <div className="start-screen">
      <div className="start-atmosphere" aria-hidden />
      <main className="start-panel">
        {showProgress && (
          <header className="start-header">
            <p className="eyebrow">OnlyVibe</p>
            <nav className="step-dots" aria-label="Setup progress">
              {STEPS.map((id, i) => (
                <span
                  key={id}
                  className={
                    i === stepIndex
                      ? "dot active"
                      : i < stepIndex
                        ? "dot done"
                        : "dot"
                  }
                  aria-current={i === stepIndex ? "step" : undefined}
                />
              ))}
            </nav>
          </header>
        )}

        {step === "welcome" && (
          <section className="step step-hero">
            <h1>OnlyVibe</h1>
            <p className="lede">
              Choose a project, set a goal, then walk into ideas to apply them.
              Commit when you&apos;re ready.
            </p>

            {gitError && (
              <p className="banner-inline bad" role="alert">
                Git is required before you can start. {gitError}
              </p>
            )}

            <button
              type="button"
              className="primary-cta"
              disabled={busy || !gitReady}
              onClick={() => void onPick()}
            >
              Choose a project
            </button>
          </section>
        )}

        {step === "bootstrap" && pendingPath && (
          <section className="step">
            <header className="start-header">
              <p className="eyebrow">OnlyVibe</p>
            </header>
            <h1>What do you want to build?</h1>
            <p className="lede">
              This folder is empty, so OnlyVibe will create{" "}
              <code>idea.txt</code> and a <code>.gitignore</code>, make the
              first Git commit, then you can walk to grow it.
            </p>

            <div className="project-card">
              <div className="project-card-main">
                <span className="project-name">{pendingLabel}</span>
                <span className="project-branch">new project</span>
              </div>
            </div>

            <label className="field-label" htmlFor="build-description">
              Description
            </label>
            <textarea
              id="build-description"
              value={buildDescription}
              onChange={(e) => setBuildDescription(e.target.value)}
              placeholder="e.g. A simple notes app with tags"
              rows={4}
              maxLength={8192}
            />

            <div className="row">
              <button
                type="button"
                className="ghost"
                disabled={busy}
                onClick={goBack}
              >
                Back
              </button>
              <button
                type="button"
                disabled={busy || !canBootstrap}
                onClick={() => void onBootstrap()}
              >
                Create starter files
              </button>
            </div>
          </section>
        )}

        {step === "project" && repository && (
          <section className="step">
            <h1>Your project</h1>
            <p className="lede">
              OnlyVibe will suggest small edits inside this folder. It needs a
              clean Git checkout on a named branch.
            </p>

            <div className="project-card">
              <div className="project-card-main">
                <span className="project-name">{projectLabel}</span>
                <span className="project-branch">{repository.branch}</span>
              </div>
              <p className="project-note ok">Ready for a coding walk</p>
            </div>

            {repository.walks.length > 0 && (
              <div className="resume-block">
                <button
                  type="button"
                  className="text-link resume-toggle"
                  onClick={() => setShowResume((v) => !v)}
                >
                  {showResume
                    ? "Hide saved walks"
                    : `Continue a saved walk (${repository.walks.length})`}
                </button>
                {showResume && (
                  <div className="resume-list">
                    {repository.walks.map((walk) => (
                      <button
                        key={walk.id}
                        type="button"
                        className="resume-item"
                        disabled={busy}
                        onClick={() => void resumeWalk(walk.id)}
                      >
                        <span>{walk.seed}</span>
                        <span className="resume-meta">
                          {walk.score} pts · {walk.distance.toFixed(0)} m
                        </span>
                      </button>
                    ))}
                  </div>
                )}
              </div>
            )}

            <div className="row">
              <button
                type="button"
                className="ghost"
                disabled={busy}
                onClick={() => void onPick()}
              >
                Change folder
              </button>
              <button type="button" disabled={busy} onClick={goNextFromProject}>
                Continue
              </button>
            </div>
          </section>
        )}

        {step === "connect" && (
          <section className="step">
            <h1>Connect</h1>
            <p className="lede">
              Coding walks use OpenAI to invent ideas and OpenCode to write them
              when you walk in. Your API key stays on this device — never in the
              project.
            </p>

            <h2 className="field-label">OpenCode</h2>
            {openCodePreflight?.fixtureMode ? (
              <div className="status-pill ok">
                Fixture mode — OpenCode not required
              </div>
            ) : openCodePreflight?.available ? (
              <div className="status-pill ok">
                OpenCode found
                {openCodePreflight.path ? ` · ${openCodePreflight.path}` : ""}
              </div>
            ) : (
              <div className="status-pill muted">
                OpenCode not found on PATH
              </div>
            )}
            {openCodePreflight &&
              !openCodePreflight.fixtureMode &&
              !openCodePreflight.available && (
                <p className="banner-inline bad" role="alert">
                  Install the OpenCode CLI (default <code>~/.opencode/bin</code>
                  ), put it on PATH, or set <code>ONLYVIBE_OPENCODE</code> to
                  its binary. Walking into ideas will fail until OpenCode is
                  available (unless you use{" "}
                  <code>ONLYVIBE_CODE_PROVIDER=fixture</code>).
                </p>
              )}

            <h2 className="field-label">OpenAI</h2>

            {openAiStatus.configured ? (
              <div className="status-pill ok">
                Connected {openAiStatus.hint ? `· ${openAiStatus.hint}` : ""}
              </div>
            ) : (
              <div className="status-pill muted">Not connected yet</div>
            )}

            <label className="field-label" htmlFor="openai-key">
              API key
            </label>
            <input
              id="openai-key"
              type="password"
              value={apiKeyInput}
              onChange={(e) => setApiKeyInput(e.target.value)}
              placeholder="Paste your key"
              autoComplete="off"
              spellCheck={false}
            />

            <div className="row">
              {openAiStatus.configured && (
                <button
                  type="button"
                  className="ghost"
                  disabled={keyBusy}
                  onClick={() => void onClearKey()}
                >
                  Remove
                </button>
              )}
              <button
                type="button"
                className="ghost"
                disabled={keyBusy || !apiKeyInput.trim()}
                onClick={() => void onSaveKey()}
              >
                {openAiStatus.configured ? "Replace key" : "Save key"}
              </button>
            </div>

            {keyMessage && <p className="key-message">{keyMessage}</p>}
            {!openAiStatus.configured && (
              <p className="hint-soft">
                You can continue without a key, but new ideas won’t generate
                until one is saved.
              </p>
            )}

            <div className="row">
              <button type="button" className="ghost" onClick={goBack}>
                Back
              </button>
              <button
                type="button"
                onClick={() => {
                  void getOpenCodePreflight()
                    .then(setOpenCodePreflight)
                    .catch(() =>
                      setOpenCodePreflight({
                        fixtureMode: false,
                        available: false,
                      }),
                    );
                  setStep("permissions");
                }}
              >
                Continue
              </button>
            </div>
          </section>
        )}

        {step === "permissions" && (
          <section className="step">
            <h1>A few permissions</h1>
            <p className="lede">
              Turn these on so OnlyVibe can suggest edits, apply them when you
              walk in, and commit when you choose.
            </p>

            <label className="check">
              <input
                type="checkbox"
                checked={consentUpload}
                onChange={(e) => setConsentUpload(e.target.checked)}
              />
              <span>
                <strong>Share code snippets</strong>
                <em>
                  Approved files may be sent to OpenAI to create proposals.
                </em>
              </span>
            </label>
            <label className="check">
              <input
                type="checkbox"
                checked={consentApply}
                onChange={(e) => setConsentApply(e.target.checked)}
              />
              <span>
                <strong>Apply swallowed proposals</strong>
                <em>
                  After you swallow a proposal, OnlyVibe can edit your files,
                  create new ones, and run your project&apos;s checks.
                </em>
              </span>
            </label>
            <label className="check">
              <input
                type="checkbox"
                checked={consentCommit}
                onChange={(e) => setConsentCommit(e.target.checked)}
              />
              <span>
                <strong>Local commits</strong>
                <em>
                  Walking into Commit saves applied changes to Git on this
                  machine.
                </em>
              </span>
            </label>

            <div className="row">
              <button type="button" className="ghost" onClick={goBack}>
                Back
              </button>
              <button
                type="button"
                disabled={!consented}
                onClick={() => setStep("intention")}
              >
                Continue
              </button>
            </div>
          </section>
        )}

        {step === "intention" && repository && (
          <section className="step">
            <h1>What’s the goal?</h1>
            <p className="lede">
              Describe what you want to improve. Ideas nearby will follow this
              intention.
            </p>

            {openCodePreflight &&
              !openCodePreflight.fixtureMode &&
              !openCodePreflight.available && (
                <p className="banner-inline bad" role="alert">
                  OpenCode is still missing — you can start walking, but
                  applying ideas will not work until it is installed.
                </p>
              )}

            <label className="field-label" htmlFor="walk-seed">
              Intention
            </label>
            <input
              id="walk-seed"
              value={seed}
              onChange={(e) => setSeed(e.target.value)}
              placeholder="e.g. Improve navigation"
              maxLength={80}
            />

            <div className="row">
              <button type="button" className="ghost" onClick={goBack}>
                Back
              </button>
              <button
                type="button"
                disabled={busy || !canStart}
                onClick={() =>
                  void startWalk(seed.trim(), {
                    consentUpload,
                    consentApply,
                    consentCommit,
                  })
                }
              >
                Start walking
              </button>
            </div>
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
