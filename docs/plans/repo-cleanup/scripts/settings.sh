#!/usr/bin/env bash
# Repo settings, same in every Witty repo. RUN AFTER 0.9.5-alpha SHIPS: "delete head branch on merge"
# would delete a non-default release head branch (e.g. a v0.9.0-alpha -> master PR), and squash-only
# changes how release merges must be done.
set -euo pipefail
OWNER=wittywilla
ALL=$(gh repo list $OWNER --limit 200 --json name -q '.[]|select(.name|startswith("Witty"))|.name')
for r in ${*:-$ALL}; do
  gh api -X PATCH repos/$OWNER/$r \
    -F delete_branch_on_merge=true -F allow_squash_merge=true -F allow_merge_commit=false -F allow_rebase_merge=false \
    -f squash_merge_commit_title=PR_TITLE -f squash_merge_commit_message=PR_BODY \
    -F allow_update_branch=true -F allow_auto_merge=false -F has_wiki=false -F has_projects=false >/dev/null
  gh api -X PUT repos/$OWNER/$r/vulnerability-alerts >/dev/null || true
  gh api -X PUT repos/$OWNER/$r/automated-security-fixes >/dev/null || true
  echo "settings ok: $r"
done
