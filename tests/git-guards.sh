#!/bin/sh
set -eu

project_dir=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
fixture_dir=$(mktemp -d)
trap 'rm -rf -- "$fixture_dir"' EXIT

git -C "$fixture_dir" init --quiet --template=
cp "$project_dir/.gitignore" "$fixture_dir/.gitignore"
cd "$fixture_dir"

assert_blocked() {
    mkdir -p -- "$(dirname -- "$1")"
    printf '%s\n' 'synthetischer Testinhalt' > "$1"
    git add --force -- "$1"
    if output=$(sh "$project_dir/.githooks/pre-commit" 2>&1); then
        printf 'The hook let test path %s through.\n' "$1" >&2
        exit 1
    fi
    test "$output" = 'Commit blocked: the index holds a file with a protected path or type.'
    git rm --cached --quiet -- "$1"
}

printf '%s\n' 'MUSIC_SYNC_MUSIC_DIR=/music' > .env.example
git add -- .gitignore .env.example
sh "$project_dir/.githooks/pre-commit"

git check-ignore --quiet -- .env.local
git check-ignore --quiet -- credentials/youtube-cookies.txt
git check-ignore --quiet -- runtime/library.sqlite
assert_blocked .env
assert_blocked config/.ENV.local
assert_blocked 'config/youtube cookies.txt'
assert_blocked 'credentials/ signing.KEY'
assert_blocked secrets/subsonic
assert_blocked state/catalog.db-wal
assert_blocked logs/sync.log

printf '%s\n' 'Git path guard checked.'
