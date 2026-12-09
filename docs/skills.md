# Curated agent skill sources

The repository includes three project skills in the [Codex project discovery directory](https://developers.openai.com/blog/skills-agents-sdk). Claude Code discovers the same skills through `.claude/skills`, which links to `.agents/skills`. Use the project workflow and its linked upstream references when changing the corresponding boundary.

- [Architecture boundaries](../.agents/skills/music-sync-boundaries/SKILL.md) for dependency changes, mapping boundaries, and state invariants.
- [Provider verification](../.agents/skills/music-sync-provider-checks/SKILL.md) for safe provider tests, secret redaction, and controlled smoke tests.
- [Web UI changes](../.agents/skills/music-sync-frontend/SKILL.md) for the Vue and shadcn-vue workflow, conflict handling and browser tests. It points to the [frontend design contract](../frontend/DESIGN.md) and the two vendored design skills below.

Two instruction-only skills were vendored from [obra/superpowers](https://github.com/obra/superpowers) at commit `22f0b463e7a5e579904dd6211a520321035526f7` (MIT): `verification-before-completion` and `systematic-debugging`. Their origin, license, review notes and local edits are recorded in [`.agents/skills/PROVENANCE.md`](../.agents/skills/PROVENANCE.md).

Two instruction-only design skills were also vendored for the Web UI. [`frontend-design`](../.agents/skills/frontend-design/) comes from [anthropics/skills](https://github.com/anthropics/skills) at commit `c82f95bc9d46711013adb11f692bcd915f559ce0` (Apache-2.0). [`avoid-ai-design`](../.agents/skills/avoid-ai-design/) comes from [funboy322/avoid-ai-design](https://github.com/funboy322/avoid-ai-design) at commit `2cac8120da96b10101b38b4a3941ae3d781e6326` (MIT). The [`unslop`](../.agents/skills/unslop/SKILL.md) skill comes from [heydamir/unslop](https://github.com/heydamir/unslop) at commit `8091f22aaf303843caf45528541f746b4767e3de` (CC BY 4.0, created by Damir Sokolovsky). Its licence is in the skill folder, and its credit line is kept. Only the instructions and references are vendored. Its scripts, reference images, and story-video steps are left out, and a note at the top of the skill says so. The upstream `scripts/detect.mjs` scanner is not vendored; the anti-pattern catalog is walked by hand as part of the checks in the design contract. The [Vercel Web Design Guidelines](https://github.com/vercel-labs/agent-skills/tree/main/skills/web-design-guidelines) were reviewed but not vendored, because that repository has no licence file. The `music-sync-frontend` skill still links to them for review. Licences, pinned commits and local edits are recorded in the provenance file.

Three instruction-only backend and review skills were vendored on 2026-12-09. [`rust-best-practices`](../.agents/skills/rust-best-practices/SKILL.md) and [`rust-review`](../.agents/skills/rust-review/SKILL.md) come from [morganlinton/BeautifulRust](https://github.com/morganlinton/BeautifulRust) at commit `b9718436d77ee7bcf17cdcb6aa27628feb95d97a` (MIT). The review skill only reads and reports; its lint files are copied as text and not used yet. [`deslop`](../.agents/skills/deslop/SKILL.md) comes from [cursor/plugins](https://github.com/cursor/plugins) at commit `1d1b72adc74c5cfef7a5fbcf8efffb6987f925ce` (MIT). Each has a Music Sync note at the top, and the licences and local edits are in the provenance file.

Two more instruction-only skills were vendored on 2026-12-09 for the Vue and performance work. [`vue-best-practices`](../.agents/skills/vue-best-practices/SKILL.md) comes from [vuejs-ai/skills](https://github.com/vuejs-ai/skills) at commit `198f0cd8f7f9c0a3d9b566ccc16de6677519ee78` (MIT). [`web-performance`](../.agents/skills/web-performance/SKILL.md) comes from [addyosmani/web-quality-skills](https://github.com/addyosmani/web-quality-skills) at commit `afa8da942115f2961fdbfa80807ea0b232ff6c00` (MIT), and its `RUM.md` reference is not vendored. The frontend design contract and `music-sync-frontend` take precedence where they differ. Each skill has a Music Sync note at the top.

Documentation work is delegated to the `docs-writer` subagent, defined in [`.claude/agents/docs-writer.md`](../.claude/agents/docs-writer.md). It runs on Haiku at low effort.

## Shortlist

- [OpenAI Codex skills guide](https://developers.openai.com/codex/skills): official discovery and authoring guidance.
- [Verification before completion](https://github.com/obra/superpowers/tree/main/skills/verification-before-completion): vendored after review and pinning; see the provenance file above.
- [shadcn-vue skill](https://www.shadcn-vue.com/docs/skills) and [repository skill source](https://github.com/unovue/shadcn-vue/tree/dev/skills/shadcn-vue) informed the Vue implementation. The generated registry components came from `shadcn-vue@2.9.0` and include the upstream MIT notice.
- [Anthropic Frontend Design](https://github.com/anthropics/skills/tree/main/skills/frontend-design) informed the UI design and [Vercel Web Design Guidelines](https://github.com/vercel-labs/agent-skills/tree/main/skills/web-design-guidelines) informed accessibility and interaction review. The project skill records the applied workflow and links to the sources.
- [Playwright accessibility testing](https://playwright.dev/docs/accessibility-testing): use as a deterministic test reference for the UI stage, alongside an accessibility scanner such as axe.

## Adoption rules

Review origin, license, instructions, and any scripts before vendoring. Record the pinned commit, license, review date, and local edits for each adopted skill. Keep project secrets outside the agent context and prefer deterministic repository checks for verification.
