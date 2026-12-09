---
name: deslop
description: Remove AI-generated code slop and clean up code style
---

# Remove AI code slop

Check the diff against main and remove AI-generated slop introduced in the branch.

Music Sync vendors this skill from Cursor's `cursor-team-kit` plugin (MIT) and adds the Rust notes below. See `.agents/skills/PROVENANCE.md`. When `main` has no earlier history to diff against, or the owner asks for a whole-tree pass, audit the files they name instead of a diff, and show the findings before editing.

## Focus Areas

- Extra comments that are unnecessary or inconsistent with local style
- Defensive checks or try/catch blocks that are abnormal for trusted code paths
- Casts to `any` used only to bypass type issues
- Deeply nested code that should be simplified with early returns
- Other patterns inconsistent with the file and surrounding codebase

In Rust code, also look for:

- `.clone()`, `.to_string()` or `.to_owned()` that only quiet the borrow checker
- `as` casts that hide a type mismatch or a lossy conversion
- `unwrap_or_default()`, `.ok()` or `let _ =` that swallow an error the caller should see
- `map_err` that throws away the cause
- Comments and doc lines that repeat the function name or narrate the next line
- Helpers, traits or generic parameters with a single caller and no second use in sight

## Guardrails

- Keep behavior unchanged unless fixing a clear bug.
- Prefer minimal, focused edits over broad rewrites.
- Keep the final summary concise (1-3 sentences).
