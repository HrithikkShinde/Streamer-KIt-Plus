# ECC + Rattle Engineering Protocol (Global Dev-Team v6 Standard)

Every project managed by `D:\dev-harness` enforces **ECC v2.2.3** (Everything Claude Code) engineering discipline + **Rattle** formal-contract & invariant thinking across Antigravity (Orchestrator) and Gemini Desktop App / Local Qwen4 (Workers).

---

## 1. ECC Fixed Execution Loop (Mandatory on Every Task)
1. **Understand** — Read `HANDOFF.md`, `.devteam/lessons.md`, `.devteam/ecc-rattle-protocol.md`, and `.devteam/tasks/NNN.txt`.
2. **Plan** — List exact files to create/edit, data contracts, and edge cases before writing code.
3. **Test First (TDD)** — Write failing tests covering happy paths, error paths, and edge cases before or alongside implementation.
4. **Implement** — Smallest clean change to pass; zero drive-by edits to unrelated files; never mutate shared objects; zero `console.log` / debug prints left behind.
5. **Verify** — Run ALL automated gates (unit/integration tests, typecheck, lint, production build) and inspect raw output. Never claim "should work".
6. **Security & Quality Self-Review** — Before reporting done, verify:
   - Zero hardcoded secrets, API keys, or tokens (env vars only).
   - Every external/API/user input validated with strict schemas (Pydantic / Zod / TypeScript).
   - All DB queries parameterized via ORM/prepared statements (zero raw SQL string interpolation).
   - Clean HTTP/error responses without leaking internal stack traces or PII.
   - High test coverage (>= 80% on newly added logic) with zero skipped or deleted tests.

---

## 2. Rattle Formal-Contract & Invariant Discipline
Apply Rattle's proof-first verification discipline to every language (Python, TypeScript, Go, Rust, etc.):
1. **Preconditions:** Explicitly validate input bounds, types, enums, and nullability at every module/API boundary.
2. **Postconditions:** Assert exact mathematical, structural, and state guarantees in automated tests (not just "didn't crash").
3. **State & Cache Invariants:**
   - Versioned/immutable caches: changing any config/schema/engine parameter MUST produce a distinct cache key and NEVER serve stale data.
   - Atomic transactions: multi-table writes and cascading deletes MUST be all-or-nothing with zero orphan rows left behind.
4. **Boundary & Wraparound Proofs:** Explicitly test `0` / max / negative / empty / null / timezone / midnight / `360°` wraparound / unicode edge cases.

---

## 3. Completion Gate
A task is complete ONLY when:
- All requirements in `.devteam/tasks/NNN.txt` are met.
- All ECC security/quality checks and Rattle invariant tests pass (`exit 0`).
- Zero stray temp/cache folders remain in the repo root.
- `HANDOFF.md` is rewritten concisely (<= 150 lines) with exact test/build commands and outputs.
