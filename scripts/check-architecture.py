#!/usr/bin/env python3
"""Check the workspace's direct dependencies and optional delivery features."""

import json
from pathlib import Path
import subprocess
import sys


ROOT = Path(__file__).resolve().parents[1]
WORKSPACE_EDGES = {
    "music-sync-core": set(),
    "music-sync-app": {"music-sync-core"},
    "music-sync-adapters": {"music-sync-core", "music-sync-app"},
    "music-sync": {"music-sync-core", "music-sync-app", "music-sync-adapters"},
}
EXTERNAL_EDGES = {
    "music-sync-core": {"serde", "url"},
    "music-sync-app": {"chrono", "serde", "uuid", "tempfile"},
    "music-sync-adapters": {
        "chrono", "libc", "md-5", "reqwest", "serde", "serde_json", "sqlx",
        "tempfile", "tokio", "url", "uuid",
    },
    "music-sync": {
        "axum", "clap", "http-body-util", "libc", "serde", "serde_json", "tempfile", "tokio",
    },
}
WEB_DEPENDENCIES = {"axum", "http-body-util", "tokio"}
WEB_FRAMEWORKS = {"axum", "axum-core"}


def cargo(*args):
    return subprocess.check_output(["cargo", *args], cwd=ROOT, text=True)


def check_manifests():
    metadata = json.loads(cargo("metadata", "--offline", "--format-version", "1", "--no-deps"))
    packages = {package["name"]: package for package in metadata["packages"]}
    errors = []
    if packages.keys() != WORKSPACE_EDGES.keys():
        errors.append("Review the workspace dependency policy for the changed crate set.")
    paths = {
        Path(package["manifest_path"]).resolve().parent: name
        for name, package in packages.items()
    }
    for package in packages.values():
        name = package["name"]
        if name not in WORKSPACE_EDGES:
            continue
        for dependency in package["dependencies"]:
            target = dependency["name"]
            scope = dependency["kind"] or "normal"
            path = dependency.get("path")
            if target in WORKSPACE_EDGES or path:
                if target not in WORKSPACE_EDGES[name] or not path or paths.get(Path(path).resolve()) != target:
                    errors.append(f"{name} → {target} is a forbidden {scope} workspace edge.")
            elif target not in EXTERNAL_EDGES[name]:
                errors.append(f"{name} → {target} is outside the {scope} dependency allowlist.")

    entry = packages.get("music-sync")
    if entry:
        dependencies = {dep["rename"] or dep["name"]: dep for dep in entry["dependencies"]}
        web_edges = {f"dep:{name}" for name in WEB_DEPENDENCIES}
        if not web_edges <= set(entry["features"].get("web", [])):
            errors.append("The web feature must explicitly enable every optional web dependency.")
        for name in sorted(WEB_DEPENDENCIES):
            dependency = dependencies.get(name, {})
            if not dependency.get("optional") or dependency.get("kind") is not None:
                errors.append(f"{name} must be an optional runtime dependency of the entry point.")
    return errors


def dependency_names(*features):
    tree = cargo(
        "tree", "--offline", "--locked", "-p", "music-sync", "--edges", "normal,build",
        "--prefix", "none", "--format", "{p}", "--no-default-features", *features,
    )
    return {line.split()[0] for line in tree.splitlines() if line.strip()}


def main():
    errors = check_manifests()
    if not errors:
        cli_only = dependency_names()
        web = dependency_names("--features", "web")
        if cli_only & WEB_FRAMEWORKS:
            errors.append(f"The CLI links web frameworks: {', '.join(sorted(cli_only & WEB_FRAMEWORKS))}.")
        if not WEB_FRAMEWORKS <= web:
            errors.append("The web build must link the optional web frameworks.")
    if errors:
        print("\n".join(errors), file=sys.stderr)
        return 1
    print("Workspace dependencies and CLI/web feature boundaries passed.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
