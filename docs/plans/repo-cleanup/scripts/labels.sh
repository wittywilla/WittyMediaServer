#!/usr/bin/env bash
# Standard label set, same in every Witty repo. Safe to re-run. Usage: labels.sh [repo ...]
set -euo pipefail
OWNER=wittywilla
ALL=$(gh repo list $OWNER --limit 200 --json name -q '.[]|select(.name|startswith("Witty"))|.name')
REPOS=${*:-$ALL}
# name|colour|description
LABELS='bug|d73a4a|Something is broken
enhancement|a2eeef|New feature or improvement
planned|0e8a16|A feature the maintainer plans to build
documentation|0075ca|Documentation only
dependencies|0366d6|Dependency updates
security|b60205|Security-related
accessibility|7057ff|Screen readers, keyboard, contrast, captions
platform:windows|ededed|Windows
platform:macos|ededed|macOS
platform:linux|ededed|Linux
platform:android|ededed|Android and Android TV
platform:apple|ededed|iOS, iPadOS and tvOS
platform:web|ededed|Web interface
good first issue|7057ff|Good for newcomers
help wanted|008672|Extra attention is needed
question|d876e3|Further information is requested
duplicate|cfd3d7|Already reported
invalid|e4e669|Not valid
wontfix|ffffff|Will not be worked on
release|fbca04|Release work'
for r in $REPOS; do
  while IFS='|' read -r n c d; do
    gh label create "$n" -R $OWNER/$r --color "$c" --description "$d" --force >/dev/null
  done <<< "$LABELS"
  echo "labels ok: $r"
done
