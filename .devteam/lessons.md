# Lessons learned

Append-only. Workers may add a line (task ID + rule); nobody deletes or rewrites existing entries.
001: judge checks raw substrings — comments must not contain forbidden tokens like DWMNCRP_DISABLED
002: task 001 left core.test.ts calling tokenizeTextWithEmotes with a 3rd platform arg; tsc build fails until emotes.ts accepts optional platform param (kickAllowed gate)
