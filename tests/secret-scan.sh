#!/bin/sh
set -eu

project_dir=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
fixture_dir=$(mktemp -d)
trap 'rm -rf -- "$fixture_dir"' EXIT
cd "$fixture_dir"
git init --quiet --template=
printf '%s\n' 'MUSIC_SYNC_MUSIC_DIR=/music' > settings.txt
git add settings.txt
sh "$project_dir/scripts/check-secrets.sh" index

fixture=$(python3 -c 'import secrets, string; print("gh"+"p_"+"".join(secrets.choice(string.ascii_letters+string.digits) for _ in range(36)))')
printf 'token = "%s"\n' "$fixture" > neutral.txt
printf '%s\n' 'neutral.txt -diff' > .gitattributes
git add neutral.txt .gitattributes
set +e
sh "$project_dir/scripts/check-secrets.sh" index > report.log 2>&1
code=$?
set -e
test "$code" -eq 1
if ! rg -qi 'github-pat|leaks found: 1' report.log || rg -Fq "$fixture" report.log; then
    printf '%s\n' 'Secret scan did not report the expected redacted finding.' >&2
    exit 1
fi
printf '%s\n' 'Gitleaks detected the synthetic staged secret and redacted its value.'
