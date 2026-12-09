#!/bin/sh
set -eu

image='docker.io/zricethezav/gitleaks@sha256:b109bc5f8f76a38196a3e413704fc5b9e3c32360bce4e4b603bd6f45b3721dbb'
mode=${1:-index}
repo=$(git rev-parse --show-toplevel)
cd "$repo"

if command -v gitleaks >/dev/null 2>&1 && test "$(gitleaks version)" = '8.30.1'; then
    scan() { gitleaks "$@" --no-banner --redact=100; }
else
    if ! command -v podman >/dev/null 2>&1 || ! podman image exists "$image"; then
        printf '%s\n' 'Gitleaks 8.30.1 or the pinned local image is required for the secret scan.' >&2
        printf 'Install the scanner or pull %s\n' "$image" >&2
        exit 1
    fi
    scan() {
        mount=$1
        shift
        podman run --pull=never --rm --network=none --read-only --volume "$mount:/scan:ro" --workdir /scan "$image" "$@" --no-banner --redact=100
    }
    container=1
fi

case "$mode" in
    index)
        scratch=$(mktemp -d)
        trap 'rm -rf -- "$scratch"' EXIT
        python3 - "$scratch" <<'PY'
import os
from pathlib import Path
import subprocess
import sys

snapshot = Path(sys.argv[1])
index = subprocess.check_output(['git', 'ls-files', '-s', '-z'])
for entry in filter(None, index.split(b'\0')):
    info, relative = entry.split(b'\t', 1)
    mode, object_id, stage = info.split()
    if stage != b'0':
        raise SystemExit('Resolve the Git index conflicts before scanning.')
    if mode == b'160000':
        continue
    path = snapshot / os.fsdecode(relative)
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open('xb') as output:
        subprocess.run(['git', 'cat-file', 'blob', object_id.decode('ascii')], stdout=output, check=True)
PY
        if test "${container:-}" = 1; then scan "$scratch" dir .; else scan dir "$scratch"; fi
        ;;
    history)
        git_dir=$(git rev-parse --absolute-git-dir)
        if test "${container:-}" = 1; then scan "$git_dir" git --log-opts='--all --full-history' .; else scan git --log-opts='--all --full-history' "$git_dir"; fi
        ;;
    *) printf '%s\n' 'Usage: sh scripts/check-secrets.sh [index|history]' >&2; exit 2 ;;
esac
