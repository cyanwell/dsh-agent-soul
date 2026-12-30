"""Unified WanwoKernel v3.0 Facade & Public-Layer Cleanliness Gate.

Binds together all 9 portable protocol engines under one clean facade backed
by `workflow.json`, `bindings.json`, and `contract.json`.
"""
from __future__ import annotations

from pathlib import Path
import re
from typing import Any

from . import alignment, assign_router, blueprint, handoff, memory_guard, research_engine, scheduler
from .workflow_engine import WorkflowSpec

FORBIDDEN_PUBLIC_PATTERNS: tuple[tuple[str, re.Pattern[str]], ...] = (
    ("WINDOWS_USER_HOME", re.compile(r"[A-Za-z]:(?:\\+|/+)Users(?:\\+|/+)[A-Za-z0-9._-]+", re.IGNORECASE)),
    ("API_KEY_PREFIX", re.compile(r"\b(?:sk-[A-Za-z0-9]{16,}|ghp_[A-Za-z0-9]{20,})\b")),
    ("PRIVATE_KEY_HEADER", re.compile(r"-----BEGIN [A-Z ]*PRIVATE KEY-----")),
)


def check_public_cleanliness(
    kernel_dir: str | Path | None = None,
    *,
    extra_patterns: tuple[tuple[str, re.Pattern[str]], ...] = (),
) -> dict[str, Any]:
    """Verify the public kernel directory contains zero user paths, credentials, or caller-banned patterns."""
    root = Path(kernel_dir) if kernel_dir else Path(__file__).resolve().parent
    patterns = FORBIDDEN_PUBLIC_PATTERNS + tuple(extra_patterns)
    findings: list[dict[str, str]] = []
    scanned = 0
    for fp in sorted(root.rglob("*")):
        if not fp.is_file() or fp.suffix not in (".py", ".mjs", ".js", ".md", ".json"):
            continue
        if "__pycache__" in fp.parts:
            continue
        text = fp.read_text(encoding="utf-8")
        if fp.name == "runtime.py":
            # Exclude only regex pattern definitions inside this file to avoid self-matching.
            text = "\n".join(
                line for line in text.splitlines()
                if "WINDOWS_USER_HOME" not in line
                and "API_KEY_PREFIX" not in line
                and "PRIVATE_KEY_HEADER" not in line
            )
        scanned += 1
        for tag, pattern in patterns:
            if pattern.search(text):
                findings.append({"file": fp.relative_to(root).as_posix(), "rule": tag})
    return {"ok": len(findings) == 0, "scanned_files": scanned, "findings": findings}


class WanwoKernel:
    """Unified runtime facade over workflow/alignment/schedule/handoff/routing/research/blueprint/memory."""

    def __init__(self, arch_dir: str | Path, handoff_db: str | Path | None = None):
        self.spec = WorkflowSpec.load(arch_dir)
        self.handoff_db = Path(handoff_db) if handoff_db else None

    def status(self) -> dict[str, Any]:
        handoff_summary = None
        if self.handoff_db and self.handoff_db.is_file():
            with handoff.Ledger(str(self.handoff_db)) as db:
                handoff_summary = db.summary()
        return {
            "ok": True,
            "kernel": "wanwo-kernel",
            "version": "3.0.0",
            "workflow": self.spec.summary(),
            "handoff": handoff_summary or {"total_orders": 0, "acked_orders": 0, "recent_states": {}},
            "public_clean": check_public_cleanliness(),
            "external_dispatch": False,
            "auto_publish": False,
        }

    def step(self, current_node: str, target_node: str, context: dict[str, Any] | None = None) -> dict[str, Any]:
        return self.spec.step_transition(current_node, target_node, context)

    def align_recover(self, current: dict[str, Any], history: list[Any], host: Any, *, now: int, isolated: bool = False) -> dict[str, Any]:
        if isolated:
            return alignment.isolated_evaluate({"current": current, "history": history, "host": host, "now": now})
        return alignment.evaluate(current, history, host, now=now)

    def schedule_simulate(
        self,
        fixture: dict[str, Any],
        scenario: str,
        policy: str,
        *,
        early_ids: set[str] | frozenset[str] | None = None,
        capacity: int | None = None,
    ) -> dict[str, Any]:
        return scheduler.simulate(fixture, scenario, policy, early_ids=early_ids, capacity=capacity)

    def handoff_ledger(self, db_path: str | Path | None = None) -> handoff.Ledger:
        target = Path(db_path) if db_path else self.handoff_db
        if target is None:
            raise ValueError("handoff db_path is required")
        target.parent.mkdir(parents=True, exist_ok=True)
        return handoff.Ledger(str(target))

    def assign_order(
        self,
        job: dict[str, Any],
        scope: dict[str, Any],
        request: dict[str, Any],
        capabilities: list[dict[str, Any]],
        grant: dict[str, Any],
        now: int,
    ) -> dict[str, Any]:
        choice = assign_router.choose_route(request, capabilities, grant, now)
        if choice["reason"] != "eligible":
            return {"status": "rejected", "choice": choice, "dispatch": False, "grants_authority": False}
        packet = assign_router.assemble_step_order(self.spec, job, scope, request, choice)
        return {"status": packet["status"], "choice": choice, "order": packet, "dispatch": False}

    def route_research(self, request: dict[str, Any], extra_methods: list[dict[str, Any]] | None = None) -> dict[str, Any]:
        return research_engine.route_methods(self.spec, request, extra_methods=extra_methods)

    def pivot_research(self, signal_event: dict[str, Any]) -> dict[str, Any]:
        return research_engine.triage_and_pivot(self.spec, signal_event)

    def audit_research_archive(self, bundle: dict[str, Any]) -> dict[str, Any]:
        return research_engine.audit_archive_completeness(self.spec, bundle)

    def project_blueprint(self, plan: dict[str, Any], facts: dict[str, Any], *, now: int) -> dict[str, Any]:
        return blueprint.project_work_map(plan, facts, now=now)

    def consolidate_decisions(self, plan: dict[str, Any], host: dict[str, Any], *, now: int) -> dict[str, Any]:
        return blueprint.consolidate_decisions(plan, host, now=now)

    def recall_memory(self, records, key, *, enabled=False, scope=None, at=None, budget=256) -> memory_guard.Result:
        return memory_guard.recall(records, key, enabled=enabled, scope=scope, at=at, budget=budget)

    def to_board_rows(
        self,
        *,
        round_no: int = 1,
        observed_at: str = "2026-12-29T00:00:00Z",
        blueprint_summary: dict[str, Any] | None = None,
        handoff_summary: dict[str, Any] | None = None,
    ) -> list[dict[str, Any]]:
        """Project safe, ASCII/ZH clean rows ready for team-board/1 ingestion."""
        wf = self.spec.summary()
        rows = [
            {
                "key": "kernel-v3-workflow",
                "round": round_no,
                "post": "P0",
                "node": "E04",
                "title": f"Kernel v3 状态机 {wf['node_count']}节点 {wf['edge_count']}边",
                "owner": "kernel",
                "host": "Local",
                "runtime": "active",
                "attention": "none",
                "deps": [],
                "parent": None,
                "next": "保持与 workflow契约同步",
                "observedAt": observed_at,
                "ok": True,
                "proof": {
                    "at": observed_at,
                    "kind": "checked",
                    "text": f"已加载 V{wf['version']} 契约",
                    "artifact": "architecture/interfaces.md",
                },
            }
        ]
        if handoff_summary is not None:
            total = int(handoff_summary.get("total_orders", 0))
            acked = int(handoff_summary.get("acked_orders", 0))
            pending = max(0, total - acked)
            rows.append(
                {
                    "key": "kernel-v3-handoff",
                    "round": round_no,
                    "post": "P6",
                    "node": "E27",
                    "title": f"四态交接账本 已核{acked} 总{total}",
                    "owner": "kernel",
                    "host": "Local",
                    "runtime": "active" if pending == 0 else "idle",
                    "attention": "none" if pending == 0 else "internal",
                    "deps": ["kernel-v3-workflow"],
                    "parent": "kernel-v3-workflow",
                    "next": "断连只读核对不自动重发",
                    "observedAt": observed_at,
                    "ok": True,
                    "proof": {
                        "at": observed_at,
                        "kind": "checked",
                        "text": f"已验 {acked} 待核 {pending}",
                        "artifact": "STATUS.md",
                    },
                }
            )
        if blueprint_summary is not None:
            ratio = str(blueprint_summary.get("verified_ratio", "0/0")).replace("/", "比")
            rows.append(
                {
                    "key": "kernel-v3-blueprint",
                    "round": round_no,
                    "post": "P7",
                    "node": "E07",
                    "title": f"蓝图里程碑核验 {ratio}",
                    "owner": "kernel",
                    "host": "Local",
                    "runtime": "active",
                    "attention": "none",
                    "deps": ["kernel-v3-workflow"],
                    "parent": "kernel-v3-workflow",
                    "next": "仅同版非作者独审计已验",
                    "observedAt": observed_at,
                    "ok": True,
                    "proof": {
                        "at": observed_at,
                        "kind": "checked",
                        "text": f"核验比例 {ratio}",
                        "artifact": "TASK.md",
                    },
                }
            )
        return rows

    def export_migration_manifest(self) -> dict[str, Any]:
        """Return portable file list and cleanliness check for downstream open-source migration."""
        root = Path(__file__).resolve().parent
        files = sorted(
            p.relative_to(root).as_posix()
            for p in root.iterdir()
            if p.is_file() and p.suffix in (".py", ".mjs", ".md")
        )
        return {
            "schema": "kernel-migration-manifest/1",
            "version": "3.0.0",
            "attribution": "Synapse_Ikaros",
            "files": files,
            "cleanliness": check_public_cleanliness(root),
        }
