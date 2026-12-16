#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
# Whether a pull request changes anything but documentation, for the workflows' first job ("changes"): a pull
# request that changes only documentation runs the docs checks and skips the builds and tests.
#
#   scripts/ci/changes.sh      (in a checkout of the pull request's merge commit, two commits deep)
#
# Writes code=true or code=false, and full=true or false, to $GITHUB_OUTPUT (or prints them). Anything that isn't a pull request, or a
# list it can't make, is code=true, so a doubt runs everything.
#
# Documentation is: Markdown and pictures under docs/, docs/LICENSE, and Markdown anywhere else outside the code's
# folders (README.md, CHANGELOG.md, .github/*.md). Not documentation, though under docs/: docs/openapi.json,
# docs/media-types.json, docs/whatsnew/ and docs/brand/, which the server builds from or tests against.
# The Rust server's files aren't Go's either: rust.yml builds and tests those.
set -uo pipefail
out=${GITHUB_OUTPUT:-/dev/stdout}
# full: the whole matrix (the workflow works it out: a run by hand or on a schedule, or a pull request labelled full-ci
# or titled [full-ci]; a push after a merge runs the light set while the runners are short).
echo "full=${FULL:-true}" >>"$out"; echo "full=${FULL:-true}"
say() { echo "code=$1" >>"$out"; echo "code=$1${2:+ ($2)}"; exit 0; }

[ "${GITHUB_EVENT_NAME:-pull_request}" = pull_request ] || say true "not a pull request"
# On a pull request the checkout is its merge commit: its first parent is the base branch as it is now.
files=$(git diff --name-only HEAD^1 HEAD 2>/dev/null) || say true "no diff"
[ -n "$files" ] || say true "no files"

code=false
while IFS= read -r f; do
  case "$f" in
    docs/openapi.json | docs/media-types.json | docs/whatsnew/* | docs/brand/*) why=$f; code=true ;;
    docs/LICENSE | docs/*.md | docs/*.png | docs/*.jpg | docs/*.jpeg | docs/*.webp | docs/*.gif | docs/*.svg) ;;
    api/* | crates/* | scripts/rust/* | Cargo.toml | Cargo.lock | deny.toml | rust-toolchain.toml | rustfmt.toml | .github/workflows/rust.yml) ;;
    web/src/* | internal/* | cmd/* | pkg/* | scripts/*) why=$f; code=true ;;
    *.md) ;;
    *) why=$f; code=true ;;
  esac
  [ "$code" = true ] && break
done <<<"$files"
echo "$files" | sed 's/^/  /'
say "$code" "${why:-documentation only}"
