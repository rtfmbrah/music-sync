# Repository guidance

The initial product scope is agreed and implementation is underway. Treat decisions in `docs/architecture.md` as accepted unless marked open or needing verification. The first complete deliverable includes the CLI, sync and library workflows, optional Vue UI, and verified Navidrome integration. There are no V1/V2 release milestones. Run only on the owner's NixOS machine until all features are complete.

Before changing the project, read [CONTEXT.md](CONTEXT.md) and the relevant living documents in `docs/`:

- [Architecture](docs/architecture.md) for boundaries and proposed technical decisions.
- [Roadmap](docs/roadmap.md) for staged work, acceptance conditions, and unresolved interview questions.
- [Security](docs/security.md) before handling credentials, logs, media paths, or deployment configuration.
- [Skills](docs/skills.md) before adding agent skills or importing third-party instructions.

Apply the project skills in [`.agents/skills/`](.agents/skills) (shared with Claude Code through the `.claude/skills` link) to boundary changes and provider work. Keep the core independent of delivery frameworks and protocol DTOs. Put adapters at the edges, compose them in an entry point, and avoid direct imports between adapters. The CLI and HTTP service call the same application library.

## Agent workflow

- The primary agent may implement changes and validate them with the repository's existing checks.
- Documentation work may use at most one documentation agent: Claude Haiku at low effort (the `docs-writer` subagent in `.claude/agents/`). Do not delegate other work to subagents.
- Record accepted architecture or product decisions and update the roadmap as work lands. Keep secrets out of source, examples, logs, agent context, and version control.

Run `sh tests/git-guards.sh` when changing Git safeguards. The roadmap lists future application and architecture checks. Do not claim checks pass unless they were run and verified.
