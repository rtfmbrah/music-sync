#!/bin/sh
# Blocks shell commands that would put credential or runtime-state contents into the agent context.
# Running the application (which reads its configured cookie file itself) is unaffected.
set -eu

command=$(jq -r '.tool_input.command // empty')
[ -n "$command" ] || exit 0

secret='(cookie[^[:space:]/]*\.(txt|json)|(^|[[:space:]/])\.env(\.[^[:space:]]*)?([[:space:]]|$)|runtime/[^[:space:]]*\.(sqlite|db)[^[:space:]]*)'
reader='(^|[[:space:];|&(])(cat|tac|less|more|head|tail|grep|egrep|rg|ag|strings|xxd|od|hexdump|base64|sed|awk|bat|nl|cut|sort|uniq|diff|cmp|cp|install|scp|rsync|curl|sqlite3|python3?|node|jq|vim?|nano|code)([[:space:]]|$)'

if printf '%s\n' "$command" | grep -Eq "$secret" && printf '%s\n' "$command" | grep -Eq "$reader"; then
    printf '%s\n' 'Blocked: this command would read a cookie, .env, or runtime database file. Use the application (e.g. `music-sync cookies status`) or ask the owner instead.' >&2
    exit 2
fi
exit 0
