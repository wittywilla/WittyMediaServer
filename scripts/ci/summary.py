# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
# A workflow's summary job: one result for the whole workflow, whichever of its jobs ran. Reads the jobs' results
# from $RESULTS (the workflow's `toJSON(needs)`), writes a table to the job summary, and fails if any job failed
# or was cancelled. A skipped job is fine: a pull request that changes only documentation skips most of them.
#
#   RESULTS='{"web": {"result": "success"}}' python3 scripts/ci/summary.py <workflow name>
import json
import os
import sys

name = sys.argv[1] if len(sys.argv) > 1 else "Workflow"
needs = json.loads(os.environ.get("RESULTS") or "{}")
rows = [f"## {name} results", "", "| Job | Result |", "|---|---|"]
rows += [f"| {job} | {v.get('result', '?')} |" for job, v in needs.items()]
bad = [job for job, v in needs.items() if v.get("result") not in ("success", "skipped")]
text = "\n".join(rows) + "\n"
print(text)
summary = os.environ.get("GITHUB_STEP_SUMMARY")
if summary:
    with open(summary, "a", encoding="utf-8") as f:
        f.write(text)
if bad:
    print(f"::error::{name}: " + ", ".join(bad) + " failed")
    sys.exit(1)
