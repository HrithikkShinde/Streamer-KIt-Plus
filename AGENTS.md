<!-- local-dev-team:v4 -->
## Local AI Dev Team — Two-Role Rules (Antigravity + Gemini App / Local Qwen4)

This project is managed by the harness at `D:\dev-harness`. State lives in `.devteam\` and `HANDOFF.md`.

### If you are Antigravity (Manager / Orchestrator)
- Read `HANDOFF.md` and `.devteam\tasks\queue.json` first.
- Plan and decompose work into `.devteam\tasks\NNN.txt`. **Never write or edit project source code** unless the user explicitly says `"code it yourself"` or `"skip dev-team"`.
- **Worker Mode A — Gemini Windows App (default interactive coder):** Write `.devteam\tasks\NNN.txt` and give the user this 1-line prompt for this project's Gemini Task:
  `Read HANDOFF.md, .devteam/lessons.md, and .devteam/tasks/NNN.txt. Complete task NNN directly in this folder, then rewrite HANDOFF.md.`
- **Worker Mode B — Local Qwen4 (hands-free / offline backup):** Run `D:\dev-harness\scripts\delegate.ps1 -Task NNN -ProjectRoot "<this folder>"`.
- **Verify:** When the worker finishes, run `python D:\dev-harness\judge\judge.py NNN` (or project lint/test/build), log the result in `.devteam\logs\progress.md`, and git-commit on pass. A task is done only when checks pass 100%.

### If you are Gemini Desktop App or Local Qwen4 (Coding Worker)
- **You ARE the coder.** Edit project files directly inside this folder (do NOT run `delegate.ps1` or act as orchestrator).
- Before editing: read `HANDOFF.md`, `.devteam\lessons.md`, and the exact `.devteam\tasks\NNN.txt` task requested.
- If `HANDOFF.md` does not exist yet, create it from the repo + `git log -n 10` first.
- Touch only the files required by the task. Keep changes minimal, run tests/lint if available, and rewrite `HANDOFF.md` (max 150 lines, terse bullets, no code dumps) before reporting done.
