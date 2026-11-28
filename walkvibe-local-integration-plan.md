# Walkvibe — Local integration plan

Version: 0.1 MVP

## 1. Scope

Walkvibe is a local-first desktop walking game. Select a local Git repository, enter a word or sentence, explore a semantic landscape, collect text, earn points, track distance and walk toward a Commit action to create a real local Git commit. No GitHub, Supabase, login, remote operations or cloud infrastructure.

## 2. Stack

- Tauri 2 and Rust: native application, filesystem, Git and persistence.
- React, Vite, TypeScript, Three.js and React Three Fiber: interface and 3D game.
- Zustand: runtime game state.
- SQLite: durable local sessions, world and collection state.
- Git CLI: native local Git operations; validate installation at startup.
- Optional Ollama: local semantic generation; bundled association vocabulary as offline fallback.

## 3. Architecture

React/Three.js → typed Tauri IPC → Rust services → local Git, SQLite and optional local model. No arbitrary shell command interface. Keep frame-by-frame movement in the frontend; persist events and periodic position snapshots through Rust.

```text
src/
  screens/StartScreen.tsx
  components/game/{World,Player,FollowCamera,WordObject,ActionObject,HUD}.tsx
  stores/gameStore.ts
  services/tauri.ts
  types/game.ts
src-tauri/
  src/{commands,repository,git,semantic,world,persistence,actions}/
  migrations/
  capabilities/
```

## 4. Onboarding

1. Open native directory picker and select an existing local Git repository.
2. Validate Git availability, repository root, current branch and status. Reject unsupported or unsafe states.
3. Explain and obtain authorization for automatic local commits of Walkvibe collection data only.
4. Enter a starting word or sentence, or resume an existing walk.
5. Generate initial nearby objects and start walking.

## 5. Game engine

Use a flat X/Z plane and animated human character. WASD and arrow keys control movement; normalize diagonal input. Use an orthographic camera with fixed orientation that continuously follows the player. Keep the HUD fixed: score, distance, pending collection count and repository/branch.

Proposed defaults: speed 3 m/s, visibility radius 20 m, generation radius 40 m, collection radius 1.2 m, chunk size 20 m, text reward 10 points, successful commit reward 100 points. One world unit equals one virtual meter.

Accumulate actual horizontal displacement after movement, excluding teleports and initial load. Use delta time for movement and camera smoothing. For exact centering, set camera position to player position plus fixed offset and look at the player every frame.

## 6. World objects

```ts
type Position = [number, number, number];
type Base = { id: string; text: string; position: Position; points: number; relatedTo: string[] };
type Collectible = Base & { type: 'word' | 'sentence'; collected: boolean };
type Action = Base & { type: 'action'; icon: string; command: 'commit'; status: 'available' | 'running' | 'completed' | 'failed' };
type WorldObject = Collectible | Action;
```

Words and short sentences are equally collectible. Actions have an icon and execute a predefined operation, not arbitrary generated text. Collected objects disappear and never respawn within the same world. Commit actions disappear only after success.

## 7. Semantic generation

Generate initial objects from the seed. Generate new chunks asynchronously as the player approaches unexplored areas, using nearby words and sentences as the primary context, plus the seed and optional collected text. Repository context is optional and local only. Keep stable object IDs and positions, deduplicate nearby text, avoid overlapping labels, and persist generated chunks. Only render uncollected objects inside the visibility radius; optionally fade at its boundary. Use a spatial index for proximity queries.

Optional Ollama provider returns validated structured text, never commands. Limit sentence length, generation count and request concurrency. Cache results. If the model is unavailable, use a bundled association dictionary; this fallback has more limited semantic coverage.

## 8. Collection and scoring

On proximity entry, send object ID and session ID to Rust. In one SQLite transaction validate the object, insert a unique collection record, mark it collected and increment score. Update the frontend after success (or reconcile optimistic updates on failure). Repeated collision events must not award duplicate points. Store pending collections in SQLite until Commit. No inventory UI is required.

## 9. Local Git integration

Proposed repository format: `.walkvibe/collections.jsonl`, one JSON record per committed batch, containing batch ID, session ID, seed, ordered collected text, distance and points. Collected text is data, not instructions to modify source code.

Commit action is available only when pending collections exist. On proximity entry:

1. Lock execution and snapshot pending IDs with a unique batch ID.
2. Revalidate canonical repository path, branch, HEAD and Git state. Reject merge/rebase/conflict states, detached HEAD and unexpected changes. Check Git identity.
3. Ensure the Walkvibe target is a regular file within the repository, not a symlink, and has no unrelated staged or unstaged changes. For MVP, reject repositories with pre-existing staged changes rather than risk altering the index.
4. Persist a durable execution intent and append the batch record atomically.
5. Stage only the intended file and commit only that path, using argument arrays and the selected repository as working directory. Never use `git add .`.
6. Verify the resulting commit contains the intended batch and no unrelated paths. Record its hash, mark collections committed, award points once and remove the action.
7. On failure, preserve pending collections and show an actionable error. Reconcile partial writes/staging safely; never reset unrelated work.

Illustrative commands (only after the checks above):

```sh
git add -- .walkvibe/collections.jsonl
git commit --only -m "walkvibe: collect ideas" -- .walkvibe/collections.jsonl
```

Git hooks can execute code and alter files; require trusted repositories and explicitly define hook policy before enabling automatic commits. No push, pull or network Git commands. Branch, diff, history and tag actions are deferred.

## 10. IPC contract

| Command | Purpose |
|---|---|
| open_repository | Validate and register selected repository |
| get_repository_status | Read local branch and status |
| create_walk | Create session from seed |
| load_walk | Restore session and nearby chunks |
| save_walk | Persist position and distance |
| generate_chunk | Generate or load stable objects |
| collect_object | Idempotent collection and reward |
| execute_action | Resolve and execute authorized action by ID |

```ts
import { invoke } from '@tauri-apps/api/core';
const result = await invoke<{ success: boolean; commitHash?: string; message: string }>('execute_action', { sessionId, actionId });
```

Rust resolves repository paths and allowed operations from registered IDs. Do not accept arbitrary shell strings or unrestricted paths.

## 11. SQLite persistence

Store the database in the application data directory, outside repositories. Tables: repositories, walks, world_chunks, world_objects, collections, commits, action_executions, settings. Use foreign keys and unique constraints on session/object collection and execution batch IDs. Save movement periodically and on orderly exit. Persist collection events immediately.

Git and SQLite cannot share a transaction. Maintain durable execution intents and reconcile on restart by inspecting the batch ID in the repository file and commit history. Do not blindly retry a commit after a crash. Serialize Git operations per repository.

## 12. Security

Use restrictive Tauri capabilities and CSP. Validate canonical paths and reject symlink escapes. Trust only explicitly selected repositories. Use Rust process argument arrays, never shell interpolation. Prevent AI text from becoming executable commands. Do not overwrite unrelated changes, auto-reset, delete branches or access remotes. Keep data local. Bind optional model communication to localhost. Surface errors without exposing sensitive repository contents.

## 13. Implementation milestones

- [x] Scaffold Tauri 2, React, Vite, TypeScript and Rust; configure capabilities.
- [x] Build repository picker, validation and seed screen.
- [x] Implement player, movement, camera and HUD.
- [x] Implement stable chunks, visibility and semantic fallback generation.
- [x] Add optional local model provider.
- [x] Implement collection, scoring, distance and SQLite persistence.
- [x] Implement safe local Commit action and recovery journal.
- [x] Add save/resume and error states.
- [x] Test temporary Git repositories and offline operation.
- [x] Package and test on target desktop platforms.

## 14. Acceptance tests

| Scenario | Expected result |
|---|---|
| Invalid repository or missing Git | Clear error; no writes |
| Enter seed | Related words and sentences appear |
| Walk and turn | Camera follows; actual route distance accumulates |
| Collect text twice | One reward; object disappears |
| Leave and return to chunk | Stable positions; collected objects remain absent |
| Reach Commit with pending text | One real local commit containing only Walkvibe data |
| Existing staged changes | Commit blocked; changes preserved |
| Unrelated unstaged changes | Remain untouched |
| Failed commit or crash | Batch preserved or reconciled without duplicate commit |
| Restart | Restore world, score, distance and pending collections |
| No internet or local model | Core gameplay works using fallback |

## 15. Open decisions

The JSONL storage format, scoring, movement parameters, SQLite schema, optional Ollama provider and staged-change rejection policy are proposed defaults. Confirm whether collected text should eventually drive actual code changes; that is explicitly outside this MVP. Decide hook policy and support for repositories without an initial commit before release. This is a specification, not an implemented or tested application.
