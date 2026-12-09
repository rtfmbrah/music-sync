---
name: music-sync-frontend
description: Builds and checks the local Vue and shadcn-vue interface of Music Sync, especially playlist editing, progress, the library, and the REST boundary.
---

# Music Sync Web UI

Read the [architecture](../../../docs/architecture.md) and the [skill selection](../../../docs/skills.md). Use the existing shadcn-vue components and screens as the reference. The interface must stay usable without network requests for fonts, scripts, or decoration.

- The backend holds files and provider credentials. The frontend sends playlist revisions and the exact IDs of existing occurrences. When the server reports a conflict, the draft is kept.
- Use the [shadcn-vue skill](https://www.shadcn-vue.com/docs/skills) for component choice and registry rules. The components come from the `shadcn-vue@2.9.0` registry. Check new imports before running them.
- Use [Anthropic Frontend Design](https://github.com/anthropics/skills/tree/main/skills/frontend-design) for typographic hierarchy and a distinct interface, and [Vercel Web Design Guidelines](https://github.com/vercel-labs/agent-skills/tree/main/skills/web-design-guidelines) for accessible states and interactions. Apply rules from these sources only after checking them against the specific screen.
- Follow the design contract in [frontend/DESIGN.md](../../../frontend/DESIGN.md): tokens, row heights, and the shared components `TrackRow`, `EmptyState`, `SourceCover`, `JobDetails`, and `PageHeader`. Build new lists from these components instead of custom markup.
- Check every visible change with the vendored [`frontend-design`](../frontend-design/SKILL.md), [`avoid-ai-design`](../avoid-ai-design/SKILL.md), and [`unslop`](../unslop/SKILL.md) skills (profile `dashboard`). Go through the catalogue in `avoid-ai-design/references/ai-tells-catalog.md` by hand, and review screenshots at 1440 and 390 pixels.
- Check changes with `npm --prefix frontend run build` and `CHROMIUM_BIN=$(command -v chromium) npm --prefix frontend test`. Use synthetic REST data for regressions and the local Rust server for boundary tests. For interaction changes, test keyboard use and a mobile width.
