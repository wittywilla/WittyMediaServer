#!/usr/bin/env bash
# Branch model (owner, 2026-12-15): testing -> nightly -> alpha. beta and stable are blank placeholders.
#   testing  new features land here (feature PRs, squash-merged). Promoted to nightly.
#   nightly  nightly builds come from here. Takes promotion PRs from testing only.
#   alpha    what has proved stable on nightly; alpha releases are tagged from here. Takes promotion PRs from nightly only.
#            alpha is the default branch.
#   beta, stable   blank README-only branches (already created); locked against change.
#
# What this does, per repo, in order:
#   1. create testing and nightly at the tip of v0.9.0-alpha
#   2. retarget open PRs (base v0.9.0-alpha, v0.8.5-alpha or the old default) to testing
#   3. rename v0.9.0-alpha to alpha (this also ends the clash with the tag of the same name)
#   4. make alpha the default branch
#   5. rulesets: testing, promotion branches, reserved branches (idempotent; rerun to update them)
#   6. with DELETE_OLD=1 only: delete the old default branch (main/master). It holds commits v0.9.0-alpha lacks.
#
# Promotions are merge commits, made by a pull request (testing -> nightly, nightly -> alpha). GitHub's
# squash and rebase rewrite commits, so the next promotion would show the same changes again; a merge commit
# keeps the original commits as ancestors. Only a plain fast-forward gives a perfectly straight line, and a
# fast-forward cannot be made through a pull request (it needs a direct push, which the rules forbid).
# So: testing is squash-only and linear (one commit per feature PR); nightly and alpha add one merge commit per promotion.
#
# RUN ONLY AFTER the coordinator session says 0.9.5-alpha is out. Backups: /Volumes/STUFF/WittyDev/repo-backups.
# Usage: [CHECKS=test] [DELETE_OLD=1] [EXTRA_BASES=independent-modules] channels.sh [--dry] [repo ...]
#   EXTRA_BASES  comma-separated further base branches whose open PRs are also retargeted to testing
#                (by default only v0.9.0-alpha, v0.8.5-alpha and the old default are). This script never deletes
#                any branch except the old default, and only with DELETE_OLD=1.
#   CHECKS  comma-separated status checks required on testing/nightly/alpha PRs (module CI job is named "test");
#           empty by default so a wrong name can't block every merge. Run workflows.sh first, then set it.
set -euo pipefail
OWNER=wittywilla; DELETE_OLD=${DELETE_OLD:-0}; EXTRA_BASES=${EXTRA_BASES:-}; CHECKS=${CHECKS:-}; DRY=0; [ "${1:-}" = "--dry" ] && { DRY=1; shift; }
# Not channel repos: the website and the catalog deploy from main; RemoteMedia is design-only.
SKIP=" WittyMediaServer.com WittyModuleCatalog WittyMediaRemoteMedia "
ALL=$(gh repo list $OWNER --limit 200 --json name -q '.[]|select(.name|startswith("Witty"))|.name')
run() { if [ $DRY = 1 ]; then echo "  DRY: $*"; else "$@" >/dev/null; fi; }

checks_json() { # $1 = comma list -> required_status_checks rule (or nothing)
  [ -z "$CHECKS" ] && return 0
  jq -nc --arg c "$CHECKS" '{type:"required_status_checks",parameters:{strict_required_status_checks_policy:false,required_status_checks:($c|split(",")|map({context:.}))}}'
}
put_ruleset() { # $1 repo, $2 json
  local name id; name=$(jq -r .name <<<"$2")
  id=$(gh api repos/$OWNER/$1/rulesets -q ".[]|select(.name==\"$name\")|.id" | head -1)
  if [ $DRY = 1 ]; then echo "  DRY: ruleset '$name' ($([ -n "$id" ] && echo update || echo create))"; return; fi
  if [ -n "$id" ]; then gh api -X PUT repos/$OWNER/$1/rulesets/$id --input - <<<"$2" >/dev/null
  else gh api repos/$OWNER/$1/rulesets --input - <<<"$2" >/dev/null; fi
}
pr_rule() { # $1 allowed merge method
  jq -nc --arg m "$1" '{type:"pull_request",parameters:{required_approving_review_count:0,dismiss_stale_reviews_on_push:false,require_code_owner_review:false,require_last_push_approval:false,required_review_thread_resolution:false,allowed_merge_methods:[$m]}}'
}
ruleset() { # $1 name, $2 comma branches, $3.. rule json
  local name=$1 br=$2; shift 2
  jq -nc --arg n "$name" --arg b "$br" --argjson rules "$(printf '%s\n' "$@" | jq -s 'map(select(. != null))')" \
    '{name:$n,target:"branch",enforcement:"active",bypass_actors:[],conditions:{ref_name:{include:($b|split(",")|map("refs/heads/"+.)),exclude:[]}},rules:$rules}'
}

for r in ${*:-$ALL}; do
  case "$SKIP" in *" $r "*) echo "skip $r"; continue;; esac
  echo "== $r"
  old=$(gh api repos/$OWNER/$r -q .default_branch)
  if gh api repos/$OWNER/$r/branches/v0.9.0-alpha >/dev/null 2>&1; then work=v0.9.0-alpha; else work=alpha; fi
  sha=$(gh api repos/$OWNER/$r/git/ref/heads/$work -q .object.sha)
  # 1. testing and nightly
  for b in testing nightly; do
    gh api repos/$OWNER/$r/git/ref/heads/$b >/dev/null 2>&1 || run gh api -X POST repos/$OWNER/$r/git/refs -f ref=refs/heads/$b -f sha=$sha
  done
  # 2. open PRs -> testing (a PR whose head is the work branch itself, such as a release PR, is only reported)
  gh pr list -R $OWNER/$r --state open --limit 200 --json number,baseRefName,headRefName \
    -q ".[]|select(.baseRefName==\"v0.9.0-alpha\" or .baseRefName==\"v0.8.5-alpha\" or .baseRefName==\"$old\" or (.baseRefName as \$bb|[\"$EXTRA_BASES\"|split(\",\")[]|select(.!=\"\")]|index(\$bb)!=null))|\"\(.number) \(.headRefName)\"" |
  while read -r n head; do
    if [ "$head" = "v0.9.0-alpha" ] || [ "$head" = "$old" ]; then echo "  leave #$n (head is $head); decide by hand"; continue; fi
    run gh pr edit $n -R $OWNER/$r --base testing
  done
  # 3. rename, 4. default branch
  [ "$work" = v0.9.0-alpha ] && run gh api -X POST repos/$OWNER/$r/branches/v0.9.0-alpha/rename -f new_name=alpha
  run gh api -X PATCH repos/$OWNER/$r -f default_branch=alpha
  # 5. rulesets
  C=$(checks_json || true)
  put_ruleset $r "$(ruleset 'Channel: testing takes feature PRs' testing \
    '{"type":"deletion"}' '{"type":"non_fast_forward"}' '{"type":"required_linear_history"}' "$(pr_rule squash)" "${C:-null}")"
  put_ruleset $r "$(ruleset 'Channel: nightly and alpha take promotion PRs' nightly,alpha \
    '{"type":"deletion"}' '{"type":"non_fast_forward"}' "$(pr_rule merge)" "${C:-null}")"
  put_ruleset $r "$(ruleset 'Channel: beta and stable are reserved' beta,stable \
    '{"type":"deletion"}' '{"type":"non_fast_forward"}' '{"type":"update"}')"
  # 6. old default
  if [ "$DELETE_OLD" = 1 ] && [ "$old" != alpha ]; then run gh api -X DELETE repos/$OWNER/$r/git/refs/heads/$old; fi
  echo "  done. Next: workflows.sh (branch lists, tag.yml, nightly.yml), then settings.sh"
done
