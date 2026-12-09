# Development

Run these checks from the repository root.

## Checks

```sh
cargo test --workspace --locked --offline
cargo test --locked --offline -p music-sync --no-default-features
python3 scripts/check-architecture.py
npm --prefix frontend ci
npm --prefix frontend run build
CHROMIUM_BIN="$(command -v chromium)" npm --prefix frontend test
sh tests/git-guards.sh
sh scripts/check-secrets.sh index
sh tests/secret-scan.sh
```

The test suite is synthetic and offline. Live YouTube and Navidrome checks are opt-in, and they are listed in [acceptance](acceptance.md).

The library import test that uses real media is ignored by default. Run it inside the Nix shell:

```sh
nix-shell .nix/shell.nix --run 'cargo test -p music-sync --test cli -- --ignored'
```

## Lints

Lints come from `[workspace.lints]` in `Cargo.toml`, which enables clippy pedantic and selected restriction lints, and from `clippy.toml`. These two commands must report no warnings:

```sh
cargo clippy --workspace --all-targets --all-features
cargo clippy --workspace --all-targets --no-default-features
```

An exception uses `#[expect(lint, reason = "...")]`. Do not use `allow`.

## Architecture

The architecture check is `scripts/check-architecture.py`. It enforces the allowed dependencies between the crates. The rules are described in [architecture](architecture.md).
