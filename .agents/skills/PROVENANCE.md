# Vendored skill provenance

| Skill | Source | Pinned commit | License | Reviewed | Local edits |
|---|---|---|---|---|---|
| `verification-before-completion` | [obra/superpowers](https://github.com/obra/superpowers/tree/22f0b463e7a5e579904dd6211a520321035526f7/skills/verification-before-completion) | `22f0b463e7a5e579904dd6211a520321035526f7` | MIT (`LICENSE` in the skill folder) | 2026-12-08 | none |
| `systematic-debugging` | [obra/superpowers](https://github.com/obra/superpowers/tree/22f0b463e7a5e579904dd6211a520321035526f7/skills/systematic-debugging) | `22f0b463e7a5e579904dd6211a520321035526f7` | MIT (`LICENSE` in the skill folder) | 2026-12-08 | Added a Music Sync security note; replaced `superpowers:` skill references with local ones; dropped `find-polluter.sh` and `condition-based-waiting-example.ts` and adjusted their references |
| `frontend-design` | [anthropics/skills](https://github.com/anthropics/skills/tree/c82f95bc9d46711013adb11f692bcd915f559ce0/skills/frontend-design) | `c82f95bc9d46711013adb11f692bcd915f559ce0` | Apache-2.0 (`LICENSE.txt` in the skill folder) | 2026-12-09 | none |
| `avoid-ai-design` | [funboy322/avoid-ai-design](https://github.com/funboy322/avoid-ai-design/tree/2cac8120da96b10101b38b4a3941ae3d781e6326) | `2cac8120da96b10101b38b4a3941ae3d781e6326` | MIT (`LICENSE` in the skill folder) | 2026-12-09 | Kept `SKILL.md` and `references/`; dropped `scripts/`, `examples/` and `docs/`; replaced the scanner section with a manual walk of the catalog |

Reviewed but not vendored: [vercel-labs/agent-skills `web-design-guidelines`](https://github.com/vercel-labs/agent-skills/tree/5a37a6329fbad3666c3207392a6a7c0110e92efb/skills/web-design-guidelines) at `5a37a6329fbad3666c3207392a6a7c0110e92efb` (the repository states MIT in its README but ships no licence file). Apply its rules from the pinned link.

The `music-sync-*` skills are written for this project. Instruction-only skills are vendored; upstream scripts are not.
