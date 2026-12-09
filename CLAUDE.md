@AGENTS.md

## Claude Code

- Project skills live in `.agents/skills/`; `.claude/skills` links to the same directory, so Codex and Claude Code share them.
- Delegate documentation work to the `docs-writer` subagent (Haiku, low effort). Do not delegate other work.
- `.claude/settings.json` denies reads of cookie files, `.env` files, and runtime state, and a PreToolUse hook blocks shell commands that would print them. Do not work around either guard.
