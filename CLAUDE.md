Read @AGENTS.md (all architecture, contracts, commands and handoff rules live there).

## Claude Code conventions (Claude-only)

- The main session is the **lead orchestrator** (Opus, high effort): owns `crates/slopflow-core/src/contracts.rs`,
  `settings.rs`, `paths.rs`, `AGENTS.md`, `docs/*`, integration in `src-tauri/src/slopflow/`, reviews and merges.
- Delegate scoped work packages from `docs/PROGRESS.md` to subagents with `model: "sonnet"`, effort `medium`,
  at most 3–4 concurrently, each in its own git worktree (`isolation: "worktree"`) with disjoint owned files.
- Every subagent brief is self-contained: goal, owned paths, frozen contracts it consumes, forbidden files,
  verification commands. Subagents never edit frozen contracts and never merge to `main`.
- After each merged slice: rebuild, run tests, update `docs/PROGRESS.md`.
