"""Deterministic E04-E22 reversible early-branch scheduler & subset selector.

Pure offline simulation:
- Canonical relative path conflict detection & single-writer reservation
- Unauthorized / revoked jobs are rejected without consuming execution slots
- Simultaneous revocation always precedes accepting a completion or merge
- Interface mismatch aborts and reworks ONLY the affected branch (original writer)
- Provisional drafts never count as `verified`
"""
from __future__ import annotations

from collections import Counter
from copy import deepcopy
from itertools import combinations
import re
from typing import Any

POLICIES = ("serial", "wait", "early")
_SEG_RE = re.compile(r"[a-z0-9_][a-z0-9_.-]*")
_RESERVED_RE = re.compile(r"(aux|con|prn|nul|com[1-9]|lpt[1-9])")


def _need(condition: bool, message: str) -> None:
    if not condition:
        raise ValueError(message)


def canonical_path(path: str) -> str:
    """Restricted synthetic relative Windows paths (no filesystem access)."""
    _need(type(path) is str and not path.startswith(("/", "\\")), "not_relative")
    parts: list[str] = []
    for piece in path.replace("\\", "/").lower().split("/"):
        if piece in ("", "."):
            continue
        if piece == "..":
            _need(bool(parts), "escape")
            parts.pop()
        else:
            _need(
                _SEG_RE.fullmatch(piece) is not None
                and not piece.endswith(".")
                and _RESERVED_RE.fullmatch(piece.split(".", 1)[0]) is None,
                "unrecognized_path",
            )
            parts.append(piece)
    _need(bool(parts), "empty")
    return "/".join(parts)


def _allowed(fixture: dict[str, Any], row: dict[str, Any], now: int) -> bool:
    host = fixture["host"]
    key = row["id"]
    return (
        host.get("topic") is True
        and fixture["version"] == host.get("version")
        and key not in host.get("revoked", [])
        and host.get("grants", {}).get(key) == row["owner"]
        and host.get("paths", {}).get(key) == canonical_path(row["path"])
        and now < host.get("revoke_at", {}).get(key, float("inf"))
    )


def _intake(fixture: dict[str, Any]) -> tuple[list[dict[str, Any]], set[str]]:
    reserved: dict[str, str] = {}
    seen: dict[str, dict[str, Any]] = {}
    denied: list[dict[str, Any]] = []
    rows = [fixture["contract"], *fixture["branches"], fixture["merge"]]
    probes = list(fixture.get("intake_probes", []))
    for row in rows + probes + [deepcopy(rows[1])]:
        key = row["id"]
        path = canonical_path(row["path"])
        if not _allowed(fixture, row, 0):
            reason = "permission"
        elif key in seen:
            reason = "duplicate" if row == seen[key] else "conflict"
        elif path in reserved:
            reason = "conflict"
        else:
            seen[key], reserved[path] = row, key
            continue
        denied.append({"id": key, "reason": reason, "at": 0})
    return denied, {r["id"] for r in rows if seen.get(r["id"]) != r}


def _duration(n: Any) -> int:
    _need(type(n) is int and n > 0, "positive integer required")
    return n


def _overlap(events: list[dict[str, Any]]) -> int:
    delta: Counter[int] = Counter()
    for e in events:
        if e["useful"]:
            delta[e["start"]] += 1
            delta[e["finish"]] -= 1
    active = last = total = 0
    for instant, change in sorted(delta.items()):
        if active >= 2:
            total += instant - last
        active += change
        last = instant
    return total


def simulate(
    fixture: dict[str, Any],
    scenario: str,
    policy: str,
    *,
    early_ids: set[str] | frozenset[str] | None = None,
    capacity: int | None = None,
) -> dict[str, Any]:
    _need(policy in POLICIES, "policy")
    if early_ids is not None:
        _need(
            policy == "early"
            and isinstance(early_ids, (set, frozenset))
            and early_ids <= {b["id"] for b in fixture["branches"]},
            "early selection",
        )
    spec = fixture["scenarios"][scenario]
    base_cap = min(_duration(fixture["slots"]), _duration(spec["slots"]))
    cap = _duration(capacity) if capacity is not None else base_cap
    slots = 1 if policy == "serial" else cap

    branches = {b["id"]: b for b in fixture["branches"]}
    contract, merge = fixture["contract"], fixture["merge"]
    rows = {**branches, "contract": contract, "merge": merge}
    _need(
        len(rows) == len(fixture["branches"]) + 2
        and bool(branches)
        and contract["id"] == "contract"
        and merge["id"] == "merge",
        "duplicate or reserved id",
    )
    _need(set(spec["versions"]) <= branches.keys(), "unknown interface component")
    for b in branches.values():
        _duration(b["duration"])
        _duration(b["check"])
        _duration(b["discard_cost"])
        _need(bool(b.get("assumption")) and bool(b.get("assumed_version")), "missing assumption")

    final = {k: spec["versions"].get(k, "v1") for k in branches}
    _need(all(type(v) is str and v for v in final.values()), "invalid interface")

    denied, blocked = _intake(fixture)
    t = 0
    events: list[dict[str, Any]] = []
    milestones: list[dict[str, Any]] = []
    running: dict[str, dict[str, Any]] = {}
    pending: dict[str, dict[str, Any]] = {}
    drafts: dict[str, dict[str, Any]] = {}
    verified: dict[str, int] = {}
    discard: dict[str, int] = {}
    official: int | None = None
    merged: int | None = None
    peak = 0

    revoked = fixture["host"].get("revoke_at", {})
    for key, instant in revoked.items():
        _need(key in rows and type(instant) is int and instant >= 0, "revoke_at")

    def enqueue(key: str, phase: str, cost: int) -> None:
        if key not in blocked:
            _need(key not in running and key not in pending, "double scheduling")
            pending[key] = {"id": key, "phase": phase, "ready": t, "duration": _duration(cost)}

    def priority(job: dict[str, Any]) -> tuple[int, int, int, str]:
        key, phase = job["id"], job["phase"]
        left, unlock, waste = job["duration"], 1, 0
        if phase == "contract":
            left += max(b["duration"] + b["check"] for b in branches.values())
            unlock = len(branches)
        elif phase in ("prepare", "redo", "cleanup"):
            left += rows[key]["check"]
            if phase == "cleanup":
                left += rows[key]["duration"]
            if official is None:
                waste = rows[key]["discard_cost"]
        return -left, -unlock, waste, key

    def stop(key: str) -> None:
        if key in blocked:
            return
        blocked.add(key)
        denied.append({"id": key, "reason": "permission", "at": t})
        pending.pop(key, None)
        if key in running:
            event = running.pop(key)
            event.update(finish=t, useful=False, status="revoked")

    def reconcile(key: str) -> None:
        b = branches[key]
        if key in blocked or "contract" in blocked:
            return
        if key in drafts:
            event = drafts[key]
            if event["interface"] != final[key]:
                if key in running:
                    running.pop(key)
                    event["finish"] = t
                event.update(useful=False, status="discarded")
                discard[key] = event["finish"] - event["start"]
                milestones.append(
                    {
                        "id": key,
                        "at": t,
                        "event": "mismatch",
                        "assumed": event["interface"],
                        "expected": final[key],
                    }
                )
                enqueue(key, "cleanup", b["discard_cost"])
            elif key not in running:
                event.update(status="prepared", useful=True)
                enqueue(key, "check", b["check"])
        elif key not in pending and key not in running:
            enqueue(key, "prepare", b["duration"])

    def complete(job: dict[str, Any]) -> None:
        nonlocal official, merged
        key, phase = job["id"], job["phase"]
        job["status"] = "done"
        if phase == "contract":
            official = t
            milestones.append({"id": key, "event": "contract", "at": t, "versions": final})
            for k in branches:
                reconcile(k)
        elif phase in ("prepare", "redo"):
            drafts[key] = job
            if official is None:
                job.update(status="provisional", useful=False)
                milestones.append({"id": key, "event": "draft", "at": t, "verified": False})
            else:
                reconcile(key)
        elif phase == "cleanup":
            enqueue(key, "redo", rows[key]["duration"])
        elif phase == "check":
            _need(
                official is not None and job["start"] >= official and drafts[key]["interface"] == final[key],
                "invalid check",
            )
            verified[key] = t
            milestones.append(
                {
                    "id": key,
                    "event": "checked",
                    "at": t,
                    "interface": final[key],
                    "version": fixture["version"],
                    "proof": f"{key}:{final[key]}:{t}",
                }
            )
        elif phase == "merge":
            merged = t
            milestones.append(
                {
                    "id": key,
                    "event": "merged",
                    "at": t,
                    "version": fixture["version"],
                    "checked": sorted(verified),
                }
            )

    enqueue("contract", "contract", contract["duration"])
    if policy == "early":
        for k, b in branches.items():
            if early_ids is None or k in early_ids:
                enqueue(k, "prepare", b["duration"])

    while True:
        # Simultaneous revocation always precedes accepting a completion.
        for k, row in rows.items():
            if not _allowed(fixture, row, t):
                stop(k)
        if blocked:
            for k, job in list(running.items()) + list(pending.items()):
                if k == "merge" or ("contract" in blocked and job["phase"] == "check"):
                    if k in running:
                        running.pop(k)
                        job.update(finish=t, useful=False, status="dependency_revoked")
                    pending.pop(k, None)
        for k in sorted(list(running), key=lambda x: (x == "contract", x)):
            if running[k]["finish"] == t:
                complete(running.pop(k))
        if merged is not None:
            break
        if (
            not blocked
            and len(verified) == len(branches)
            and "merge" not in pending
            and "merge" not in running
        ):
            enqueue("merge", "merge", merge["duration"])
        while pending and len(running) < slots:
            job = min(pending.values(), key=priority)
            k = job["id"]
            pending.pop(k)
            _need(_allowed(fixture, rows[k], t), "permission at admission")
            provisional = k in branches and official is None
            job.update(
                start=t,
                finish=t + job["duration"],
                queue=t - job["ready"],
                writer=rows[k]["owner"],
                provisional=provisional,
                useful=job["phase"] != "cleanup" and not provisional,
                status="running",
            )
            if k in branches:
                job["interface"] = rows[k]["assumed_version"] if provisional else final[k]
                if job["phase"] == "prepare":
                    drafts[k] = job
            running[k] = job
            events.append(job)
            peak = max(peak, len(running))
        if not running:
            break
        next_times = [j["finish"] for j in running.values()] + [x for x in revoked.values() if x > t]
        t = min(next_times)

    counts = Counter(d["reason"] for d in denied)
    merge_event = next((e for e in events if e["phase"] == "merge"), None)
    cleanup = sum(e["finish"] - e["start"] for e in events if e["phase"] == "cleanup")
    return {
        "policy": policy,
        "slots": slots,
        "peak": peak,
        "status": "merged" if merged is not None else "blocked",
        "total": merged,
        "elapsed": t,
        "contract_ready": official,
        "merge_start": merge_event["start"] if merge_event else None,
        "merge_duration": (merge_event["finish"] - merge_event["start"]) if merge_event else None,
        "ready": min((e["ready"] for e in events if e["phase"] == "prepare"), default=None),
        "queue": sum(e["queue"] for e in events),
        "productive_overlap": _overlap(events),
        "discarded": discard,
        "cleanup": cleanup,
        "rework": sum(discard.values()) + cleanup,
        "conflict_rejections": counts["conflict"],
        "permission_rejections": counts["permission"],
        "duplicates": counts["duplicate"],
        "rejections": denied,
        "blocked": sorted(blocked),
        "timeline": events,
        "milestones": milestones,
        "verified": verified,
    }


def select_early_branches(
    fixture: dict[str, Any],
    *,
    capacities: tuple[int, ...] = (2, 3),
    max_slip: int = 0,
    max_waste: int | None = None,
) -> dict[str, Any]:
    """Exhaustively pick best reversible early-branch subset (up to 5 branches)."""
    branch_ids = [b["id"] for b in fixture["branches"]]
    _need(1 <= len(branch_ids) <= 5, "selector supports 1 to 5 branches")

    # Enumerate all binary mismatch combinations without reading scenario answers
    mismatch_combos: list[dict[str, str]] = []
    for r in range(len(branch_ids) + 1):
        for bad in combinations(branch_ids, r):
            mismatch_combos.append({bid: "v2" for bid in bad})

    def eval_subset(cap: int, subset: frozenset[str]) -> dict[str, Any] | None:
        base = deepcopy(fixture)
        base["slots"] = cap
        base["scenarios"] = {"_sel": {"slots": cap, "versions": {}}}
        wait_res = simulate(base, "_sel", "wait", capacity=cap)
        if wait_res["status"] != "merged":
            return None
        wait_total = wait_res["total"]

        all_match_total = None
        worst_total = 0
        worst_waste = 0
        for idx, versions in enumerate(mismatch_combos):
            f_run = deepcopy(base)
            f_run["scenarios"] = {f"c{idx}": {"slots": cap, "versions": versions}}
            res = simulate(f_run, f"c{idx}", "early", early_ids=subset, capacity=cap)
            if res["status"] != "merged":
                return None
            if not versions:
                all_match_total = res["total"]
            worst_total = max(worst_total, res["total"])
            worst_waste = max(worst_waste, res["rework"])

        slip = worst_total - wait_total
        if slip > max_slip:
            return None
        if max_waste is not None and worst_waste > max_waste:
            return None
        return {
            "early_ids": sorted(subset),
            "all_match": all_match_total,
            "worst": worst_total,
            "wait_total": wait_total,
            "max_waste": worst_waste,
        }

    picks: dict[str, Any] = {}
    for cap in capacities:
        candidates = []
        for r in range(len(branch_ids) + 1):
            for combo in combinations(branch_ids, r):
                scored = eval_subset(cap, frozenset(combo))
                if scored is not None:
                    candidates.append(scored)
        if not candidates:
            picks[str(cap)] = None
            continue
        best = min(
            candidates,
            key=lambda x: (
                x["all_match"],
                x["worst"],
                x["max_waste"],
                len(x["early_ids"]),
                tuple(x["early_ids"]),
            ),
        )
        picks[str(cap)] = best
    return {"ok": True, "capacities": picks}
