# Walkvibe

Local-first desktop walking game for Git repositories. Select a local repo, enter a seed word, explore a semantic landscape, collect text, and create real local commits of Walkvibe collection data only.

## Stack

- Tauri 2 + Rust (Git, SQLite, IPC)
- React + Vite + TypeScript + Three.js / React Three Fiber
- Zustand for runtime state
- Optional Ollama on `127.0.0.1:11434` with bundled association fallback

## Develop

```bash
npm install
npm run tauri dev
```

## Test

```bash
npm run test:rust
npm run build
```

## Notes

- Database lives in the app data directory, not inside repositories.
- Commit writes only `.walkvibe/collections.jsonl` via `git add --` / `git commit --only`.
- Repositories with staged changes are rejected for Commit to avoid index interference.
