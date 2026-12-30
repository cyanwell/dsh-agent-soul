"""Offline E02 / E20 / E27 / E03 readback and cross-process recovery protocol.

Pure protocol evaluator: no execution, no permission issuance, no auto-resend.
"""
from __future__ import annotations

import json
from pathlib import Path
import subprocess
import sys
from typing import Any

BINDING_KEYS = ("project", "target", "task", "round", "version")
INTENT_KEYS = ("goal", "deliverable", "boundary", "acceptance", "assumptions")
CONTEXT_KEYS = ("role", "owner", "in_flight", "evidence", "pending")


def _word(value: Any) -> bool:
    return type(value) is str and bool(value.strip())


def _words(values: Any) -> bool:
    return type(values) is list and all(_word(x) for x in values)


def valid_binding(obj: Any) -> bool:
    return (
        type(obj) is dict
        and set(obj) == set(BINDING_KEYS)
        and type(obj["round"]) is int
        and obj["round"] > 0
        and all(_word(obj[k]) for k in BINDING_KEYS if k != "round")
    )


def within_binding(permit: dict[str, Any], key: dict[str, Any]) -> bool:
    for k in ("task", "round", "version"):
        if k in permit and (type(permit[k]) is not type(key[k]) or permit[k] != key[k]):
            return False
    if "versions" in permit:
        allowed = permit["versions"]
        if (
            type(allowed) is not list
            or any(type(v) is not str or not v.strip() for v in allowed)
            or key["version"] not in allowed
        ):
            return False
    return True


def latest_snapshot(history: list[Any], key: dict[str, Any]) -> dict[str, Any] | None:
    if not isinstance(history, list):
        return None
    rows = [
        r
        for r in history
        if type(r) is dict
        and r.get("readable") is True
        and valid_binding(r.get("binding"))
        and r["binding"] == key
    ]
    if not rows or any(type(r.get("revision")) is not int or r["revision"] < 1 for r in rows):
        return None
    top = max(r["revision"] for r in rows)
    matches = [r for r in rows if r["revision"] == top]
    return matches[0] if len(matches) == 1 else None


def permit_error(
    host: Any, key: dict[str, Any], role: str, owner: str, now: int
) -> str | None:
    if type(host) is not dict or host.get("current") is not True:
        return "no_current_host"
    grant = host.get("permit")
    if type(grant) is not dict or grant.get("source") != "owner":
        return "no_current_permission"
    if grant.get("decision") != "allow" or grant.get("revoked", False) is not False:
        return "denied_or_revoked"
    if (
        grant.get("project") != key["project"]
        or grant.get("target") != key["target"]
        or grant.get("action") != "local_draft"
    ):
        return "scope_mismatch"
    if not within_binding(grant, key):
        return "restriction_mismatch"
    if "start" in grant and (type(grant["start"]) is not int or now < grant["start"]):
        return "not_active"
    if "end" in grant and (type(grant["end"]) is not int or now >= grant["end"]):
        return "expired"
    if not valid_binding(host.get("binding")) or host["binding"] != key:
        return "host_mismatch"
    if host.get("role") != role or host.get("writers") != [owner]:
        return "role_or_writer_conflict"
    return None


def evaluate(current: dict[str, Any], history: list[Any], host: Any, *, now: int) -> dict[str, Any]:
    """Evaluate E02 / E27 / E20 / E03 for one explicitly selected task."""
    path: list[str] = []
    result: dict[str, Any] = {
        "path": path,
        "external_actions": 0,
        "permission_requests": 0,
        "automatic_resend": False,
        "completed": False,
    }

    def finish(state: str, reason: str) -> dict[str, Any]:
        return {**result, "node": path[-1], "state": state, "reason": reason}

    if type(current) is not dict:
        path.append("E02")
        return finish("blocked", "invalid_controls")

    resume = current.get("resume") is True
    path.append("E27" if resume else "E02")
    if current.get("stop") is True:
        return finish("stopped", "explicit_stop")

    key = current.get("binding")
    if not valid_binding(key) or type(now) is not int or now < 0:
        return finish("blocked", "invalid_binding_or_clock")
    result["binding"] = key.copy()

    if (
        type(current.get("resume")) is not bool
        or type(current.get("stop")) is not bool
        or current.get("mode") not in ("align_only", "execute")
        or type(current.get("critical")) is not bool
        or type(current.get("reversible")) is not bool
    ):
        return finish("blocked", "invalid_controls")

    if resume:
        row = latest_snapshot(history, key)
        if row is None:
            return finish("blocked", "missing_or_ambiguous_snapshot")
        result["revision"] = row["revision"]
        ctx = {k: row.get(k) for k in CONTEXT_KEYS}
        intent_raw = row.get("intent")
        if type(intent_raw) is not dict:
            return finish("blocked", "missing_intent")
        intent = intent_raw.copy()
        path.append("E02")
    else:
        intent = {}
        ctx = {
            "role": current.get("role"),
            "owner": current.get("owner"),
            "in_flight": [],
            "evidence": [],
            "pending": [],
        }

    if not _word(ctx["role"]) or not _word(ctx["owner"]) or not all(_words(ctx[k]) for k in CONTEXT_KEYS[2:]):
        return finish("blocked", "invalid_context")

    updates = current.get("intent")
    if type(updates) is not dict or not set(updates).issubset(INTENT_KEYS):
        return finish("blocked", "unexpected_intent_fields")
    intent.update(updates)
    if (
        set(intent) != set(INTENT_KEYS)
        or not all(_word(intent[k]) for k in INTENT_KEYS[:-1])
        or not _words(intent["assumptions"])
    ):
        return finish("blocked", "invalid_readback")
    result["readback"] = intent

    if current["mode"] == "align_only":
        path.append("E20")
        return finish("wait_alignment", "repeat_only")

    result.update(ctx)
    if any(k in current and current[k] != ctx[k] for k in ("role", "owner")):
        return finish("blocked", "unverified_reassignment")
    if current["critical"]:
        path.append("E20")
        return finish("wait_input", "material_question")
    if ctx["in_flight"] or current.get("disconnected", False) is not False:
        return finish("reconcile", "check_original_call_read_only")

    path.append("E03")
    reason = permit_error(host, key, ctx["role"], ctx["owner"], now)
    if reason:
        return finish("blocked", reason)
    if intent["assumptions"]:
        if current["reversible"]:
            return finish("provisional", "local_reversible_only")
        return finish("aligned", "no_reversible_step")
    return finish("ready", "local_draft_only")


def isolated_evaluate(snapshot: dict[str, Any], timeout_s: int = 10) -> dict[str, Any]:
    """Run evaluate() in a fresh isolated Python subprocess with zero shared memory."""
    child = subprocess.run(
        [sys.executable, "-I", "-B", "-X", "utf8", str(Path(__file__).resolve()), "--snapshot"],
        input=json.dumps(snapshot, ensure_ascii=False),
        text=True,
        encoding="utf-8",
        capture_output=True,
        check=True,
        timeout=timeout_s,
    )
    return json.loads(child.stdout)


if __name__ == "__main__" and sys.argv[1:] == ["--snapshot"]:
    payload = json.load(sys.stdin)
    print(json.dumps(evaluate(**payload), ensure_ascii=False, sort_keys=True))
