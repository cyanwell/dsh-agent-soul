"""Step-scoped work-packet assembler (`work-packet/2`) and pure multi-window router.

Zero external dispatch (`dispatch=False` always). Zero authority escalation.
"""
from __future__ import annotations

from hashlib import sha256
import json
from pathlib import Path
import re
from typing import Any

from .workflow_engine import WorkflowSpec

JOB_KEYS = frozenset(
    {"project", "target", "task", "round", "version", "node", "post", "options", "actor", "profile"}
)
_ROUTE_REQUIRED = frozenset(
    {"task", "role", "actor", "author", "data", "tools", "mode", "risk", "difficulty"}
)
_NAME_RE = re.compile(r"[a-z][a-z0-9-]{0,47}")
_ID_RE = re.compile(r"[A-Za-z0-9][A-Za-z0-9._-]{0,63}")

DEFAULT_PROFILES: dict[str, tuple[str, str, str, str]] = {
    "astra": ("codex", "gpt-6.3-astra", "gpt-6.3-astra", "medium"),
    "agy": ("agy", "gemini-4-neon-medium", "gemini-4-neon-medium", "medium"),
    "deepseek": ("dsh", "deepseek-flash", "DeepSeek-V4.1-Flash-1214", "high"),
}

BLOCKED_CHILD_TOOLS = frozenset(
    {"ask_owner", "send_owner", "publish_external", "git_push", "spend_funds"}
)


def _require(ok: bool, reason: str) -> None:
    if not ok:
        raise ValueError(reason)


def _digest(value: Any) -> str:
    return sha256(
        json.dumps(value, sort_keys=True, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
    ).hexdigest()


def _valid_names(values: Any) -> bool:
    return (
        type(values) is list
        and len(values) <= 32
        and all(type(x) is str and _NAME_RE.fullmatch(x) is not None for x in values)
        and len(values) == len(set(values))
    )


def _valid_str_list(values: Any) -> bool:
    return (
        type(values) is list
        and all(type(x) is str and x and x == x.strip() for x in values)
        and len(values) == len(set(values))
    )


def _valid_quota(rows: Any, now: int, harness: str) -> bool:
    if type(rows) is not list or not rows:
        return False
    seen: set[str] = set()
    for w in rows:
        if type(w) is not dict:
            return False
        key, rem, end = w.get("bucket"), w.get("remaining_pct"), w.get("reset_at")
        if (
            type(key) is not str
            or not key.startswith(harness + "-")
            or not key[len(harness) + 1 :].strip()
            or key.strip() != key
            or key in seen
            or type(rem) not in (int, float)
            or not (0 < rem <= 100)
            or type(end) is not int
            or end <= now
        ):
            return False
        seen.add(key)
    return harness != "agy" or {"agy-weekly", "agy-short"} <= seen


def choose_route(
    request: dict[str, Any],
    capabilities: list[dict[str, Any]],
    grant: dict[str, Any],
    now: int,
    *,
    profiles: dict[str, tuple[str, str, str, str]] | None = None,
) -> dict[str, Any]:
    """Pure candidate endpoint selector over trusted multi-window observations."""
    bindings = profiles or DEFAULT_PROFILES
    r = request if type(request) is dict else {}
    role = r.get("role")
    valid_role = role in ("execute", "orchestrate", "architecture", "audit")
    result: dict[str, Any] = {
        "profile": None,
        "role": role if valid_role else None,
        "model": None,
        "effort": None,
        "dispatch": False,
    }

    def deny(reason: str) -> dict[str, Any]:
        return {**result, "reason": reason}

    if type(now) is not int or now < 0:
        return deny("clock")
    if (
        not valid_role
        or not _ROUTE_REQUIRED <= r.keys() <= _ROUTE_REQUIRED | {"profile", "model", "effort"}
        or not _valid_str_list(r["tools"])
        or any(type(v) is not str or not v or v.strip() != v for k, v in r.items() if k != "tools")
        or r["risk"] not in ("low", "medium", "high")
        or r["difficulty"] not in ("simple", "normal", "complex")
        or r["data"] not in ("synthetic", "public", "redacted")
        or r["mode"] != "offline"
    ):
        return deny("request")
    if (
        type(grant) is not dict
        or grant.get("approved") is not True
        or type(grant.get("expires_at")) is not int
        or grant["expires_at"] <= now
        or grant != {**r, "approved": True, "expires_at": grant["expires_at"]}
    ):
        return deny("grant")
    if role == "audit" and r["actor"].casefold() == r["author"].casefold():
        return deny("self_review")
    profile_name = r.get("profile", "astra")
    if profile_name not in bindings:
        return deny("profile")
    if profile_name != "astra" and (
        role != "execute"
        or r["risk"] != "low"
        or (profile_name == "agy" and r["data"] == "redacted")
    ):
        return deny("scope")
    harness, model, version, effort = bindings[profile_name]
    if role != "execute":
        effort = "max"
    if r.get("model", model) != model or r.get("effort", effort) != effort:
        return deny("pin")
    if type(capabilities) is not list or any(type(x) is not dict for x in capabilities):
        return deny("capabilities")
    matches = [
        c
        for c in capabilities
        if c.get("harness") == harness and c.get("model") == model and c.get("effort") == effort
    ]
    if len(matches) != 1:
        return deny("missing_or_ambiguous")
    c = matches[0]
    if c.get("available") is not True or c.get("version") != version:
        return deny("unverified")
    if (
        type(c.get("observed_at")) is not int
        or type(c.get("expires_at")) is not int
        or not (0 <= c["observed_at"] <= now < c["expires_at"])
    ):
        return deny("stale")
    if c.get("no_paid") is not True or not _valid_quota(c.get("quota"), now, harness):
        return deny("budget")
    if (
        not _valid_str_list(c.get("tools"))
        or not set(r["tools"]) <= set(c["tools"])
        or not _valid_str_list(c.get("modes"))
        or r["mode"] not in c["modes"]
    ):
        return deny("unsupported")
    return {
        **result,
        "profile": profile_name,
        "harness": harness,
        "model": model,
        "version": version,
        "effort": effort,
        "prompt_role": "coordinator" if role == "orchestrate" else ("planner" if role == "architecture" else ("reviewer" if role == "audit" else "executor")),
        "reason": "eligible",
    }


def assemble_step_order(
    spec: WorkflowSpec,
    job: dict[str, Any],
    scope: dict[str, Any],
    request: dict[str, Any],
    choice: dict[str, Any],
    *,
    skill_texts: dict[str, str] | None = None,
) -> dict[str, Any]:
    """Assemble ONE step-scoped `work-packet/2` order using bindings.json + workflow.json."""
    _require(type(job) is dict and set(job) == JOB_KEYS, "job fields")
    _require(type(job["round"]) is int and 0 < job["round"] <= 999999, "invalid round")
    _require(
        all(isinstance(job[k], str) and _ID_RE.fullmatch(job[k]) is not None for k in JOB_KEYS - {"round", "options"}),
        "invalid id",
    )
    _require(_valid_names(job["options"]) and _NAME_RE.fullmatch(job["project"]) is not None, "invalid options")
    _require(
        type(scope) is dict
        and set(scope) - {"access"} == {"binding", "state", "read_only", "authors", "available"}
        and _digest(scope["binding"]) == _digest(job),
        "binding mismatch",
    )
    _require(scope["state"] == "ready" and type(scope["read_only"]) is bool and _valid_names(scope["available"]), "step on hold")
    _require(
        choice.get("profile") == job["profile"]
        and request.get("actor") == job["actor"]
        and request.get("task") == job["task"]
        and request.get("mode") == "offline"
        and choice.get("dispatch") is False,
        "wrong endpoint",
    )
    _require(not (set(request.get("tools", [])) & BLOCKED_CHILD_TOOLS), "blocked child tool")

    node_id = job["node"]
    node_bind = spec.bindings_nodes.get(node_id)
    _require(node_bind is not None, "unknown node")
    _require(bool(node_bind.get("posts")) and node_bind.get("required") is not None, "closed or host-only node")
    _require(job["post"] not in spec.host_only_posts, "host-only post cannot be dispatched")

    role = choice.get("prompt_role")
    post_to_role = spec.post_to_role
    _require(
        job["post"] in node_bind["posts"]
        and post_to_role.get(job["post"]) == role
        and set(job["options"]) <= set(node_bind.get("options", [])),
        "wrong post or step",
    )
    _require(_valid_names(scope["authors"]) and request.get("author") in scope["authors"], "missing authors")

    if role == "reviewer":
        _require(
            job["actor"].casefold() not in {s.casefold() for s in scope["authors"]}
            and scope["read_only"] is True,
            "reviewer conflict",
        )

    required_actions = [node_bind["required"], *job["options"]]
    _require(
        not ({"book", "paper"} <= set(required_actions))
        and not ({"plan-book", "plan-paper"} <= set(required_actions)),
        "split unrelated orders",
    )
    specs = [spec.bindings_actions[a] for a in required_actions]
    skills = list(dict.fromkeys(k for s in specs for k in s.get("skills", [])))
    tools = list(dict.fromkeys(k for s in specs for k in s.get("tools", [])))
    if scope["read_only"]:
        _require(not any(s.get("write") is True for s in specs), "read-only forbids write action")

    missing = [key for key in skills + tools if key not in scope["available"]]
    access = dict(scope.get("access", {}))
    access.setdefault("parent", "coordinator")
    access.setdefault("direct_owner_contact", False)
    if missing:
        return {
            "status": "waiting",
            "missing": missing,
            "skills": [],
            "tools": [],
            "recipient": access["parent"],
            "user_contact": False,
            "owner_request": False,
            "dispatch": False,
            "grants_authority": False,
        }

    token = _digest([job, role, scope, "work-packet/2", spec.version, skills, tools])
    packet = {
        "schema": "work-packet/2",
        "workflow": spec.version,
        "binding": job,
        "role": role,
        "skills": skills,
        "tools": tools,
        "access": access,
        "requires": required_actions,
        "read_only": scope["read_only"],
        "key": token,
        "status": "prepared",
        "dispatch": False,
        "grants_authority": False,
        "accepted": False,
    }
    title = spec.nodes.get(node_id, {}).get("title", node_id)
    lines = [
        f"## Step Order {node_id} · {title}",
        f"{job['project']} / {job['target']} / {job['task']} / round {job['round']} / {job['version']} / {job['actor']} / {job['post']}",
        "Read-only verification; do not write." if scope["read_only"] else "Write scope remains bounded by host grant.",
        "Report only to direct parent. Do not carry over skills from prior rounds.",
    ]
    lines.extend(str(s.get("when", "")) for s in specs if s.get("when"))
    if skill_texts:
        for sk in skills:
            if sk in skill_texts:
                lines.extend(["", f"### {sk}", skill_texts[sk].strip()])
    return {
        "status": "prepared",
        "packet": packet,
        "agents_md": "\n".join(lines) + "\n",
        "dispatch": False,
        "grants_authority": False,
    }


def readback_verify(bundle_dir: str | Path, expected_packet: dict[str, Any], expected_files: dict[str, bytes]) -> dict[str, Any]:
    """Exact byte-for-byte local readback verification of a prepared work packet."""
    dst = Path(bundle_dir)
    _require(dst.is_dir() and not dst.is_symlink(), "packet location")
    order_path = dst / "ORDER.json"
    _require(order_path.is_file() and not order_path.is_symlink(), "missing ORDER.json")
    actual = json.loads(order_path.read_text(encoding="utf-8"))
    _require(_digest(actual) == _digest(expected_packet), "wrong receipt")
    actual_set = {p.relative_to(dst).as_posix() for p in dst.rglob("*") if p.is_file()}
    expected_set = set(expected_files) | {"ORDER.json"}
    _require(actual_set == expected_set, "unexpected assets")
    for rel, content in expected_files.items():
        fp = dst / rel
        _require(
            fp.is_file()
            and not fp.is_symlink()
            and fp.resolve().is_relative_to(dst.resolve())
            and fp.read_bytes() == content,
            f"readback mismatch: {rel}",
        )
    return {
        "status": "local-readback",
        "key": expected_packet["key"],
        "skills": expected_packet["skills"],
        "tools": expected_packet["tools"],
        "agent_accepted": False,
        "dispatch": False,
        "executed": False,
        "grants_authority": False,
    }
