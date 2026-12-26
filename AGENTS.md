<!-- local-dev-team:v6 -->
## Local AI Dev Team — Two-Role Rules (Antigravity + Gemini App / Local Qwen4) + ECC & Rattle

This project is managed by the harness at `D:\dev-harness`. State lives in `.devteam\` and `HANDOFF.md`.

### If you are Antigravity (Manager / Orchestrator — Quota-Saver)
- Read `HANDOFF.md` and `.devteam\tasks\queue.json` first.
- Plan and decompose work into `.devteam\tasks\NNN.txt`, embedding task-specific **ECC v2.2.3** (TDD, security, validation) and **Rattle** (preconditions, postconditions, state/boundary invariants) checks. **Never write/edit project source code AND never run heavy whole-repo audits, bug hunts, or multi-subagent reviews inside Antigravity** unless the user explicitly says `"code it yourself"` or `"skip dev-team"`. Delegate BOTH coding and heavy audits/reviews to the worker.
- **Worker Mode A — Gemini Windows App (default interactive worker):** Write `.devteam\tasks\NNN.txt` (for audits, tell Gemini to save findings to `.devteam\out\NNN-audit.md`) and **ALWAYS** end your reply with a copyable 1-line prompt for this project's Gemini Task:
  `Read HANDOFF.md, .devteam/lessons.md, .devteam/ecc-rattle-protocol.md, and .devteam/tasks/NNN.txt. Complete task NNN directly in this folder, then rewrite HANDOFF.md.`
- **Worker Mode B — Local Qwen4 (hands-free / offline backup):** Run `D:\dev-harness\scripts\delegate.ps1 -Task NNN -ProjectRoot "<this folder>"`.
- **Verify:** When the worker finishes, read `.devteam\out\NNN-audit.md` (for audits) or run `python D:\dev-harness\judge\judge.py NNN` / lint / test / build (for code), log in `.devteam\logs\progress.md`, and git-commit on pass.

### If you are Gemini Desktop App or Local Qwen4 (Coding & Audit Worker)
- **You ARE the worker.** Edit project files or run full codebase audits directly inside this folder (do NOT run `delegate.ps1` or act as orchestrator).
- Before starting: read `HANDOFF.md`, `.devteam\lessons.md`, `.devteam\ecc-rattle-protocol.md`, and the exact `.devteam\tasks\NNN.txt` task requested.
- Follow `.devteam\ecc-rattle-protocol.md` strictly (ECC TDD + security self-review + Rattle preconditions/postconditions/invariants/boundary tests).
- If `HANDOFF.md` does not exist yet, create it from the repo + `git log -n 10` first.
- For audits/reviews: write structured findings (file paths, line numbers, severity, root cause) to `.devteam\out\NNN-audit.md`.
- For code tasks: touch only the files required, run all tests/typecheck/lint/build gates, and rewrite `HANDOFF.md` (max 150 lines, terse bullets, no code dumps) before reporting done.
