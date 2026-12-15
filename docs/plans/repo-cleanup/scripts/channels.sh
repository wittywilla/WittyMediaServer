#!/usr/bin/env bash
# Long-lived branches (owner's decision, 2026-12-15), the same five in every channel repo:
#   alpha    = renamed from v0.9.0-alpha (open PRs are retargeted by GitHub); becomes the default branch
#   testing, nightly = created at alpha's tip
#   beta, stable     = already created as blank, README-only "reserved" branches (blank.py); left as they are
#   old main/master is kept unless DELETE_OLD=1 (it holds commits that v0.9.0-alpha does not).
# RUN ONLY AFTER the coordinator session says 0.9.5-alpha is out. Backups: /Volumes/STUFF/WittyDev/repo-backups.
# Usage: channels.sh [--dry] [repo ...]
set -euo pipefail
OWNER=wittywilla; DEFAULT=alpha; DELETE_OLD=${DELETE_OLD:-0}; DRY=0; [ "${1:-}" = "--dry" ] && { DRY=1; shift; }
# Not channel repos: the website and the catalog deploy from main; RemoteMedia is design-only.
SKIP=" WittyMediaServer.com WittyModuleCatalog WittyMediaRemoteMedia "
ALL=$(gh repo list $OWNER --limit 200 --json name -q '.[]|select(.name|startswith("Witty"))|.name')
run() { if [ $DRY = 1 ]; then echo "DRY: $*"; else "$@"; fi; }
for r in ${*:-$ALL}; do
  case "$SKIP" in *" $r "*) echo "skip $r"; continue;; esac
  old=$(gh api repos/$OWNER/$r -q .default_branch)
  sha_old=$(gh api repos/$OWNER/$r/git/ref/heads/$old -q .object.sha)
  # 1. rename the working branch (retargets open PRs)
  if gh api repos/$OWNER/$r/branches/v0.9.0-alpha >/dev/null 2>&1; then
    run gh api -X POST repos/$OWNER/$r/branches/v0.9.0-alpha/rename -f new_name=alpha
  fi
  sha_alpha=$(gh api repos/$OWNER/$r/git/ref/heads/alpha -q .object.sha 2>/dev/null || echo "$sha_old")
  # 2. create the other channels
  for b in nightly testing; do
    run gh api -X POST repos/$OWNER/$r/git/refs -f ref=refs/heads/$b -f sha=$sha_alpha || true
  done
  # 3. default branch, then PRs still aimed at the old default
  run gh api -X PATCH repos/$OWNER/$r -f default_branch=$DEFAULT
  for n in $(gh pr list -R $OWNER/$r --base $old --state open --json number -q '.[].number'); do
    run gh pr edit $n -R $OWNER/$r --base alpha
  done
  # 4. optionally remove the old default branch; the ruleset below protects the channel branches
  [ "$DELETE_OLD" = 1 ] && [ "$old" != "$DEFAULT" ] && run gh api -X DELETE repos/$OWNER/$r/git/refs/heads/$old
  run gh api repos/$OWNER/$r/rulesets --input - <<JSON
{"name":"Channel branches","target":"branch","enforcement":"active","bypass_actors":[],
 "conditions":{"ref_name":{"include":["refs/heads/alpha","refs/heads/beta","refs/heads/stable","refs/heads/nightly","refs/heads/testing"],"exclude":[]}},
 "rules":[{"type":"deletion"},{"type":"non_fast_forward"},{"type":"required_linear_history"},
  {"type":"pull_request","parameters":{"required_approving_review_count":0,"dismiss_stale_reviews_on_push":false,"require_code_owner_review":false,"require_last_push_approval":false,"required_review_thread_resolution":false}}]}
JSON
  echo "channels done: $r (also edit workflow 'branches:' lists that name main/master/v0.*, and RELEASE-CHANNELS.md)"
done
