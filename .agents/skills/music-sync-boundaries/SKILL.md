---
name: music-sync-boundaries
description: Plans and checks changes to module boundaries, dependencies, and responsibilities between the domain, the application, the adapters, the CLI, and the HTTP API in Music Sync.
---

# Music Sync Architecture Boundaries

Read the [architecture](../../../docs/architecture.md) and the [project context](../../../CONTEXT.md) first. Keep the decisions the project has recorded, and settle open product rules against the [roadmap](../../../docs/roadmap.md) before you write them into code.

- Assign the change to a system boundary. The application defines the port from the view of its use case. The matching adapter translates the data and errors of its external system at that boundary. The entry point connects adapters and the application.
- Treat video ID, recording identity, release, audio file, and playlist position as separate lifecycles. Do not treat equal title and artist alone as the same item.
- Check changes to sync or persistence with a retry, a partial failure, and a restart. For a boundary change, also check the direct Cargo dependency graph of the CLI and, once it exists, the web build. Use synthetic fixtures and the real CLI entry points for acceptance tests.
- Update the architecture document when an interface, a dependency direction, or an error responsibility changes. Link each decision to the test that covers it.
