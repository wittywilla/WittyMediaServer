#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
# Whether a pull request changes anything but documentation, for the workflows' first job ("changes"): a pull
# request that changes only documentation runs the docs checks and skips the builds and tests.
#
#   scripts/ci/changes.sh      (in a checkout of the pull request's merge commit, two commits deep)
#
# Writes these to $GITHUB_OUTPUT (or prints them), each true or false:
#   code  anything but documentation, the Rust server and its tests; the docs job runs without it
#   go    what the Go server is built from or tested against
#   web   what the web app is built from or checked against
#   rust  what the Rust server is built from
#   docs  documentation
#   full  the whole matrix is wanted
# Anything that isn't a pull request, or a list it can't make, is true throughout, so a doubt runs everything. So does
# a file no line below names.
#
# Documentation is: Markdown and pictures under docs/, docs/LICENSE, and Markdown anywhere else outside the code's
# folders (README.md, CHANGELOG.md, .github/*.md). Not documentation, though under docs/: docs/openapi.json,
# docs/media-types.json, docs/whatsnew/ and docs/brand/, which the server builds from or tests against.
set -uo pipefail
out=${GITHUB_OUTPUT:-/dev/stdout}
# full: the whole matrix (the workflow works it out: a run by hand or on a schedule, or a pull request labelled full-ci
# or titled [full-ci]; a push after a merge runs the light set while the runners are short).
echo "full=${FULL:-true}" >>"$out"; echo "full=${FULL:-true}"
all() {
  for k in code go web rust docs; do echo "$k=true" >>"$out"; done
  echo "everything ($1)"; exit 0
}

[ "${GITHUB_EVENT_NAME:-pull_request}" = pull_request ] || all "not a pull request"
# On a pull request the checkout is its merge commit: its first parent is the base branch as it is now.
files=$(git diff --name-only HEAD^1 HEAD 2>/dev/null) || all "no diff"
[ -n "$files" ] || all "no files"

go=false web=false rust=false docs=false
while IFS= read -r f; do
  case "$f" in
    docs/openapi.json | docs/media-types.json | docs/whatsnew/*) go=true web=true ;;
    # The brand's drawings and what is made from them, which the Rust checks compare (crates/witty-icons).
    docs/brand/* | assets/icons/* | themes/*) go=true web=true rust=true ;;
    web/public/*) web=true rust=true ;;
    docs/LICENSE | docs/*.md | docs/*.png | docs/*.jpg | docs/*.jpeg | docs/*.webp | docs/*.gif | docs/*.svg) docs=true ;;
    docs/plans/*.json) ;; # the Go-removal ledger: go-left.yml checks it
    api/* | crates/* | Cargo.toml | Cargo.lock | deny.toml | rust-toolchain.toml | rustfmt.toml | .github/workflows/rust.yml | .github/actions/rust-setup/*) rust=true ;;
    scripts/rust/* | scripts/e2e/* | .github/workflows/e2e.yml | .github/workflows/go-left.yml | .github/workflows/parity-counts.yml) ;;
    scripts/ci/* | .github/actions/*) go=true web=true rust=true ;;
    web/*) web=true ;;
    internal/i18n/*) go=true web=true ;;
    internal/* | cmd/* | pkg/* | go.mod | go.sum | packaging/*) go=true ;;
    scripts/*) go=true web=true ;;
    *.md) docs=true ;;
    *) go=true web=true ;;
  esac
done <<<"$files"
code=false; if [ "$go" = true ] || [ "$web" = true ]; then code=true; fi
echo "$files" | sed 's/^/  /'
for k in code go web rust docs; do echo "$k=${!k}" >>"$out"; echo "$k=${!k}"; done
