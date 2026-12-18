#!/usr/bin/env bash
# Repo settings, same in every Witty repo. RUN AFTER 0.9.5-alpha SHIPS (with or after channels.sh).
# Squash and merge commits are both enabled at repo level; the channel rulesets (channels.sh) then allow
# only squash on testing and only merge commits (promotions) on nightly and alpha. Rebase is off.
# "Delete head branch on merge" is safe once feature branches are all that get merged: nightly and alpha are
# promotion PRs whose heads are testing and nightly, and the rules forbid deleting those branches.
set -euo pipefail
OWNER=wittywilla
ALL=$(gh repo list $OWNER --limit 200 --json name -q '.[]|select(.name|startswith("Witty"))|.name')
for r in ${*:-$ALL}; do
  gh api -X PATCH repos/$OWNER/$r \
    -F delete_branch_on_merge=true -F allow_squash_merge=true -F allow_merge_commit=true -F allow_rebase_merge=false \
    -f squash_merge_commit_title=PR_TITLE -f squash_merge_commit_message=PR_BODY \
    -f merge_commit_title=PR_TITLE -f merge_commit_message=PR_BODY \
    -F allow_update_branch=true -F allow_auto_merge=false -F has_wiki=false -F has_projects=false >/dev/null
  gh api -X PUT repos/$OWNER/$r/vulnerability-alerts >/dev/null || true
  gh api -X PUT repos/$OWNER/$r/automated-security-fixes >/dev/null || true
  echo "settings ok: $r"
done
