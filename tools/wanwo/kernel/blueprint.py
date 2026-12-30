"""Pure projection of work-map/1 milestones, independent reviews, and decisions."""
from __future__ import annotations

from collections import deque
from typing import Any
import re

_ALIAS_RE = re.compile(r"[a-z][a-z0-9-]{0,19}")
_LABEL_RE = re.compile(r"[A-Za-z\u3400-\u4dbf\u4e00-\u9fff]{1,12}")
_HEX64_RE = re.compile(r"[0-9a-f]{64}")

_DECISION_BINDING = (
    "id", "project", "version", "line", "to", "milestone", "round",
    "action", "scope", "object", "reason", "evidence", "reversible",
)
_DECISION_SUBJECT = (
    "project", "version", "line", "milestone", "round", "action", "scope", "object"
)
_DECISION_STATES = ("approved", "denied", "revoked", "expired")


def _require(ok: bool, why: str) -> None:
    if not ok:
        raise ValueError(why)


def _fields(obj: Any, names: str) -> None:
    _require(type(obj) is dict and obj.keys() == set(names.split()), "unexpected fields")


def _name(value: Any) -> str:
    _require(type(value) is str and _ALIAS_RE.fullmatch(value) is not None, "invalid identifier")
    return value


def _integer(value: Any, minimum: int = 0) -> int:
    _require(type(value) is int and value >= minimum, "invalid integer")
    return value


def _items(value: Any) -> list[Any]:
    _require(type(value) is list, "list required")
    return value


def _nodes(items: Any, fields: str) -> dict[str, dict[str, Any]]:
    result: dict[str, dict[str, Any]] = {}
    for item in _items(items):
        _fields(item, fields)
        key = _name(item["id"])
        _require(key not in result, "duplicate id")
        _require(
            type(item["label"]) is str and _LABEL_RE.fullmatch(item["label"]) is not None,
            "invalid label",
        )
        result[key] = item.copy()
    return result


def _hierarchy(raw: Any) -> tuple[dict[str, dict[str, Any]], list[str]]:
    lines = _nodes(raw, "id label parent")
    _require(1 <= len(lines) <= 9, "expected root plus at most eight lines")
    roots: list[str] = []
    for line in lines.values():
        line.update(children=[], milestones=[], verified=0, total=0)
    for key, line in lines.items():
        parent = line["parent"]
        if parent is None:
            roots.append(key)
        else:
            _require(_name(parent) in lines, "missing parent")
            lines[parent]["children"].append(key)
    _require(len(roots) == 1, "expected one root")
    order: list[str] = []
    queue = deque(roots)
    while queue:
        key = queue.popleft()
        order.append(key)
        queue.extend(lines[key]["children"])
    _require(len(order) == len(lines), "line cycle")
    return lines, order


def _network(
    plan: dict[str, Any], lines: dict[str, dict[str, Any]]
) -> tuple[dict[str, dict[str, Any]], dict[int, dict[str, int]]]:
    nodes = _nodes(plan["milestones"], "id label line round")
    _require(bool(nodes) and lines.keys().isdisjoint(nodes), "empty map or ambiguous id")
    rounds: dict[int, dict[str, int]] = {}
    for key, node in nodes.items():
        line = _name(node["line"])
        _require(line in lines, "missing line")
        lines[line]["milestones"].append(key)
        index = _integer(node["round"], 1)
        rounds.setdefault(index, {"round": index, "verified": 0, "total": 0})["total"] += 1
        node.update(upstream=[], downstream=[], gate_in=[], gate_out=[])
    _require(max(rounds) == len(rounds), "rounds must start at one and be contiguous")
    pairs: set[tuple[str, str]] = set()
    for edge in _items(plan["edges"]):
        _fields(edge, "source target kind")
        a, b = _name(edge["source"]), _name(edge["target"])
        kind = edge["kind"]
        _require(a in nodes and b in nodes and a != b and (a, b) not in pairs, "invalid or duplicate connection")
        pairs.add((a, b))
        start, end = nodes[a]["round"], nodes[b]["round"]
        _require(
            type(kind) is str and ((kind == "depends" and start == end) or (kind == "gate" and start < end)),
            "wrong direction or kind",
        )
        nodes[a]["downstream"].append(b)
        nodes[b]["upstream"].append(a)
        if kind == "gate":
            nodes[a]["gate_out"].append(b)
            nodes[b]["gate_in"].append(a)
    return nodes, rounds


def _reviews(raw: Any, nodes: dict[str, dict[str, Any]]) -> dict[str, dict[str, Any]]:
    reviews: dict[str, dict[str, Any]] = {}
    seen: set[str] = set()
    for item in _items(raw):
        _fields(item, "id round author reviewer decision proof at expires")
        key = _name(item["id"])
        _require(key in nodes and key not in reviews, "unknown or repeated review")
        _require(
            _integer(item["round"], 1) == nodes[key]["round"]
            and _name(item["author"]) == nodes[key]["line"],
            "mismatched review",
        )
        _name(item["reviewer"])
        _require(
            type(item["decision"]) is str
            and item["decision"] in ("pending", "passed", "failed", "revoked", "error"),
            "invalid decision",
        )
        proof = item["proof"]
        _require(type(proof) is str and (not proof or _HEX64_RE.fullmatch(proof) is not None), "invalid proof")
        if proof:
            _require(proof not in seen, "proof reuse")
            seen.add(proof)
        _require(_integer(item["expires"]) > _integer(item["at"]), "invalid review interval")
        reviews[key] = item
    return reviews


def _node_state(node: dict[str, Any], reviews: dict[str, dict[str, Any]], now: int) -> str:
    if node["blocked_by"]:
        return "blocked"
    record = reviews.get(node["id"])
    if not record:
        return "ready"
    if record["at"] > now:
        return "invalid"
    if record["decision"] in ("revoked", "error", "failed"):
        return record["decision"]
    if record["expires"] <= now:
        return "expired"
    if record["decision"] == "pending":
        return "pending"
    if not record["proof"] or record["author"] == record["reviewer"]:
        return "invalid"
    if any(reviews[parent]["at"] >= record["at"] for parent in node["upstream"]):
        return "invalid"
    return "verified"


def project_work_map(plan: dict[str, Any], facts: dict[str, Any], *, now: int) -> dict[str, Any]:
    """Project verified/blocked milestone status from work-map/1 + independent review facts."""
    _integer(now)
    _fields(plan, "schema project version lines milestones edges")
    _fields(facts, "project version reviews")
    _require(plan["schema"] == "work-map/1", "unsupported schema")
    for field in ("project", "version"):
        _require(_name(plan[field]) == _name(facts[field]), "snapshot mismatch")
    lines, parents_first = _hierarchy(plan["lines"])
    nodes, rounds = _network(plan, lines)
    reviews = _reviews(facts["reviews"], nodes)

    remaining = {k: len(n["upstream"]) for k, n in nodes.items()}
    queue = deque(k for k, count in remaining.items() if not count)
    visited = 0
    while queue:
        key = queue.popleft()
        visited += 1
        node = nodes[key]
        node["blocked_by"] = [k for k in node["upstream"] if nodes[k]["state"] != "verified"]
        node["state"] = _node_state(node, reviews, now)
        node["proof"] = ""
        line = lines[node["line"]]
        line["total"] += 1
        if node["state"] == "verified":
            node["proof"] = reviews[key]["proof"]
            line["verified"] += 1
            rounds[node["round"]]["verified"] += 1
        for target in node["downstream"]:
            remaining[target] -= 1
            if remaining[target] == 0:
                queue.append(target)
    _require(visited == len(nodes), "dependency cycle")
    for key in reversed(parents_first[1:]):
        line = lines[key]
        parent = lines[line["parent"]]
        parent["total"] += line["total"]
        parent["verified"] += line["verified"]
    verified = lines[parents_first[0]]["verified"]
    total = len(nodes)
    return {
        "project": plan["project"],
        "version": plan["version"],
        "verified": verified,
        "total": total,
        "verified_ratio": f"{verified}/{total}",
        "nodes": list(nodes.values()),
        "lines": list(lines.values()),
        "rounds": [rounds[i] for i in range(1, len(rounds) + 1)],
        "edges": [edge.copy() for edge in plan["edges"]],
    }


def _empty_decisions() -> dict[str, Any]:
    return {
        "ok": False,
        "reason": "invalid_snapshot",
        "routes": [],
        "groups": [],
        "covered": [],
        "blocked": [],
        "duplicates": 0,
        "sent": False,
        "executed": False,
    }


def _tree(source: dict[str, Any]) -> tuple[str, dict[str, str], dict[str, tuple[str, int]]]:
    routes: dict[str, str] = {}
    for line in source["lines"]:
        if type(line) is not dict:
            raise ValueError("invalid_line")
        key, parent = _name(line["id"]), line["parent"]
        _require(key != "owner" and key not in routes, "invalid_line")
        routes[key] = "owner" if parent is None else _name(parent)
        _require(parent != "owner", "owner_reserved")
    roots = [key for key, target in routes.items() if target == "owner"]
    _require(len(roots) == 1, "missing_or_multiple_leads")
    done = {"owner"}
    for key in routes:
        seen: set[str] = set()
        cur = key
        while cur not in done:
            _require(cur in routes, "missing_parent")
            _require(cur not in seen, "cycle")
            seen.add(cur)
            cur = routes[cur]
        done.update(seen)
    milestones: dict[str, tuple[str, int]] = {}
    for m in source["milestones"]:
        if type(m) is not dict:
            raise ValueError("invalid_milestone")
        key, line = _name(m["id"]), _name(m["line"])
        _require(key not in milestones and line in routes, "invalid_milestone")
        milestones[key] = (line, _integer(m["round"], 1))
    _require(bool(milestones), "missing_milestones")
    return roots[0], routes, milestones


def _validate_decision_row(row, plan, routes, milestones, extra):
    _require(type(row) is dict and set(row) == set(_DECISION_BINDING).union(extra), "invalid_fields")
    for field in _DECISION_BINDING:
        if field == "round":
            _integer(row[field], 1)
        elif field == "reversible":
            _require(type(row[field]) is bool, "invalid_reversibility")
        else:
            _name(row[field])
    _require(all(row[k] == plan[k] for k in ("project", "version")), "wrong_version_or_project")
    _require(routes.get(row["line"]) == row["to"], "invalid_route")
    _require(milestones.get(row["milestone"]) == (row["line"], row["round"]), "wrong_milestone")


def _classify_request(request, decisions, now):
    reasons: list[str] = []
    if not request["platform_ok"]:
        reasons.append("platform_missing")
    matches = []
    for record in decisions:
        same_subject = all(request[k] == record[k] for k in _DECISION_SUBJECT)
        same_id = request["id"] == record["id"]
        if not same_id and not same_subject:
            continue
        if not all(request[k] == record[k] for k in _DECISION_BINDING):
            reasons.append("binding_mismatch")
        if not record["confirmed"]:
            reasons.append("unconfirmed")
        if record["status"] != "approved":
            reasons.append(record["status"])
        if record["expires_at"] <= now:
            reasons.append("expired")
        if record["starts_at"] > now:
            reasons.append("not_yet_valid")
        matches.append(record)
    if len(matches) > 1:
        reasons.append("conflict")
    if reasons:
        return "blocked", list(dict.fromkeys(reasons))
    return ("covered" if matches else "pending"), []


def consolidate_decisions(plan: dict[str, Any], host: dict[str, Any], *, now: int) -> dict[str, Any]:
    """Group similar pending decisions; hold BOTH items when same subject uses different ids."""
    result = _empty_decisions()
    try:
        _require(type(plan) is dict and type(host) is dict, "invalid_snapshot")
        _integer(now, 1)
        _require(host["confirmed"] is True, "unconfirmed_host")
        _require(_integer(host["expires_at"], 1) > now, "expired_host")
        identity = host["identity"]
        _require(
            type(identity) is dict and identity["confirmed"] is True and _integer(identity["expires_at"], 1) > now,
            "unconfirmed_identity",
        )
        for key in ("project", "version"):
            _require(_name(plan[key]) == _name(host[key]) == _name(identity[key]), "wrong_version_or_project")
        lead, routes, milestones = _tree(plan)
        _require("lead" not in plan or _name(plan["lead"]) == lead, "wrong_lead")
        _require(lead == _name(host["lead"]) == _name(identity["line"]), "wrong_lead")
        _require((lead, routes, milestones) == _tree(host), "host_plan_mismatch")
        decisions = _items(host["decisions"])
        for row in decisions:
            _validate_decision_row(row, plan, routes, milestones, ("starts_at", "expires_at", "status", "confirmed"))
            _require(type(row["confirmed"]) is bool and row["status"] in _DECISION_STATES, "invalid_decision")
            _require(_integer(row["starts_at"], 1) < _integer(row["expires_at"], 1), "invalid_window")
        seen: dict[str, dict[str, Any]] = {}
        groups: dict[tuple[Any, ...], dict[str, Any]] = {}
        for row in _items(host["requests"]):
            _validate_decision_row(row, plan, routes, milestones, ("platform_ok",))
            _require(type(row["platform_ok"]) is bool, "invalid_platform_flag")
            key = row["id"]
            if key in seen:
                _require(row == seen[key], "conflicting_request")
                result["duplicates"] += 1
                continue
            seen[key] = row
        subjects: dict[tuple[Any, ...], int] = {}
        for row in seen.values():
            subject = tuple(row[k] for k in _DECISION_SUBJECT)
            subjects[subject] = subjects.get(subject, 0) + 1
        for row in seen.values():
            if subjects[tuple(row[k] for k in _DECISION_SUBJECT)] > 1:
                result["blocked"].append({**row, "reasons": ["conflicting_subject"]})
                continue
            state, reasons = _classify_request(row, decisions, now)
            if state == "pending":
                bucket = {k: row[k] for k in ("line", "to", "scope", "action")}
                group = groups.setdefault(tuple(bucket.values()), {**bucket, "draft": True, "items": []})
                group["items"].append(dict(row))
            else:
                result[state].append({**row, "reasons": reasons})
        result.update(
            ok=True,
            reason="checked",
            groups=list(groups.values()),
            routes=[{"line": k, "to": v} for k, v in routes.items()],
        )
        return result
    except (ValueError, KeyError, TypeError) as exc:
        return {**_empty_decisions(), "reason": str(exc) or "invalid_snapshot"}
