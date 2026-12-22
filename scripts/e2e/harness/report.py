# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
"""The report: which parity rows are proven end to end, which fail and which wait, and who owns each failure."""
import json

from . import resources
from .owners import OWNERS

ORDER = ["failed", "pending", "blocked", "passed"]
ROW_WORD = {"passed": "proven", "failed": "failing", "pending": "pending", "blocked": "blocked"}


def rows_of(steps):
    """A row is proven when every step naming it passed; failing when any failed; else pending or blocked."""
    by = {}
    for s in steps:
        for r in s.rows:
            by.setdefault(r, []).append(s)
    out = {}
    for r, ss in by.items():
        outcomes = {s.outcome for s in ss}
        worst = next(o for o in ORDER if o in outcomes)
        out[r] = (worst, ss)
    return out


def cell(text):
    return text.replace("|", "\\|").replace("\n", " ")[:300]


def write(folder, meta, steps, known):
    folder.mkdir(parents=True, exist_ok=True)
    rows = rows_of(steps)
    counts = {w: sum(1 for o, _ in rows.values() if o == w) for w in ORDER}
    data = {
        "meta": meta,
        "steps": [s.as_json() for s in steps],
        "rows": {
            r: {"outcome": ROW_WORD[o], "owner": known[r].owner, "parityStatus": known[r].status,
                "page": known[r].page, "feature": known[r].feature}
            for r, (o, _) in sorted(rows.items())
        },
        "counts": {ROW_WORD[k]: v for k, v in counts.items()},
    }
    (folder / "e2e-report.json").write_text(json.dumps(data, indent=2))

    L = ["# End-to-end report", ""]
    L.append(f"Server `{meta.get('server')}` from `{meta.get('commit', '?')}`, on {meta.get('platform')}, "
             f"{meta.get('date')}. Modules: {meta.get('modules') or 'none installed'}.")
    L.append("")
    L.append(f"**{counts['passed']} rows proven end to end**, {counts['failed']} failing, {counts['pending']} pending "
             f"(their piece isn't in this build yet), {counts['blocked']} blocked by an earlier step.")
    L.append("")
    pv = meta.get("preview")
    if pv:
        L.append(f"**Preview run ({pv.get('group')})**: the base with these open branches merged, so their pieces are tested before "
                 "they land. " + "; ".join(f"`{b['branch']}`@{b['rev'][:9]} ({b.get('gives', '')})"
                                           for b in pv["merged"]) + ".")
        for b in pv["left out"]:
            L.append(f"- Left out, didn't merge: `{b['branch']}`@{b['rev'][:9]} (owner {b.get('owner')}): {b['why']}")
        L.append("")
    L += resources.markdown(meta.get("resources"))
    L.append("| Scenario | Passed | Failed | Pending | Blocked |")
    L.append("|---|---|---|---|---|")
    for name in dict.fromkeys(s.scenario for s in steps):
        ss = [s for s in steps if s.scenario == name]
        c = {o: sum(1 for s in ss if s.outcome == o) for o in ORDER}
        L.append(f"| {name} | {c['passed']} | {c['failed']} | {c['pending']} | {c['blocked']} |")
    L.append("")

    failed = [s for s in steps if s.outcome == "failed"]
    if failed:
        L.append("## Failures, by owner")
        L.append("")
        for owner in dict.fromkeys(s.owner for s in failed):
            L.append(f"### {OWNERS.get(owner, owner)}")
            L.append("")
            for s in (s for s in failed if s.owner == owner):
                note = "" if getattr(s, "gating", True) else ", not gating: the module's own pin"
                L.append(f"- **{s.scenario}: {s.what}** ({', '.join(s.rows) or 'no row'}{note})")
                L.append("")
                L.append("  ```")
                for line in s.detail.strip().splitlines()[:12]:
                    L.append("  " + line[:400])
                L.append("  ```")
            L.append("")

    pending = [s for s in steps if s.outcome == "pending"]
    if pending:
        L.append("## Pending: not in this build yet")
        L.append("")
        L.append("| Scenario | Step | Rows | Owner | Why |")
        L.append("|---|---|---|---|---|")
        for s in pending:
            L.append(f"| {s.scenario} | {cell(s.what)} | {', '.join(s.rows)} | {s.owner} | {cell(s.detail)} |")
        L.append("")

    L.append("## Rows")
    L.append("")
    L.append("Parity status is what the row's page says today; end to end is what this run showed.")
    L.append("")
    L.append("| Row | End to end | Parity status | Owner | Feature |")
    L.append("|---|---|---|---|---|")
    for r, (o, _) in sorted(rows.items(), key=lambda kv: (ORDER.index(kv[1][0]), kv[0])):
        k = known[r]
        L.append(f"| {r} | {ROW_WORD[o]} | {k.status} | {k.owner} | {cell(k.feature)} |")
    L.append("")
    text = "\n".join(L)
    (folder / "e2e-report.md").write_text(text)
    return data, text
