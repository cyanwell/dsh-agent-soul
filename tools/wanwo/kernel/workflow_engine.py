"""V9.1 Single-Source-of-Truth Workflow State Machine.

Loads `workflow.json`, `bindings.json`, and `contract.json` directly from an
architecture directory so runtime behavior can never drift from the diagrams.
"""
from __future__ import annotations

from dataclasses import dataclass
import json
from pathlib import Path
from typing import Any

RESEARCH_LINE_MAP: dict[str, dict[str, Any]] = {
    "C5": {"post": "P1", "role": "科研子规划", "nodes": ("R05", "R06")},
    "C6": {"post": "EXEC", "role": "研究情报", "nodes": ("R15", "R21")},
    "C7": {"post": "EXEC", "role": "实施与分析", "nodes": ("R07", "R22")},
    "C8": {"post": "P7", "role": "独立审核与复现", "nodes": ("E07", "R13")},
}

CONVERSATION_NODES = tuple(f"C{i}" for i in range(1, 9))

ALLOWED_REPORT_EDGES: set[tuple[str, str]] = {
    ("always_on", "owner"),
    ("owner", "always_on"),
    ("P0", "always_on"),
    ("always_on", "P0"),
    *((c, "P0") for c in CONVERSATION_NODES),
    *(("P0", c) for c in CONVERSATION_NODES),
}


class WorkflowError(ValueError):
    """Raised when an architecture contract, binding, or transition is invalid."""


@dataclass(frozen=True)
class WorkflowSpec:
    arch_dir: Path
    version: str
    schema: str
    nodes: dict[str, dict[str, Any]]
    edges: tuple[dict[str, Any], ...]
    edge_map: dict[tuple[str, str], list[dict[str, Any]]]
    interfaces: dict[str, str]
    loops: dict[str, dict[str, Any]]
    roles: dict[str, dict[str, Any]]
    methods: dict[str, dict[str, Any]]
    gates: dict[str, Any]
    branches: dict[str, Any]
    bindings_nodes: dict[str, dict[str, Any]]
    bindings_actions: dict[str, dict[str, Any]]
    contract: dict[str, Any]

    @classmethod
    def load(cls, arch_dir: str | Path) -> "WorkflowSpec":
        base = Path(arch_dir)
        wf_path = base / "workflow.json"
        bd_path = base / "bindings.json"
        ct_path = base / "contract.json"
        for p in (wf_path, bd_path, ct_path):
            if not p.is_file():
                raise WorkflowError(f"missing contract file: {p.name}")

        wf = json.loads(wf_path.read_text(encoding="utf-8"))
        bd = json.loads(bd_path.read_text(encoding="utf-8"))
        ct = json.loads(ct_path.read_text(encoding="utf-8"))

        nodes = {str(n["id"]): dict(n) for n in wf.get("nodes", [])}
        edges_list = [dict(e) for e in wf.get("edges", [])]
        edge_map: dict[tuple[str, str], list[dict[str, Any]]] = {}
        for e in edges_list:
            src_node = str(e["src"]).split(".", 1)[0]
            dst_node = str(e["dst"]).split(".", 1)[0]
            edge_map.setdefault((src_node, dst_node), []).append(e)

        raw_if = ct.get("interfaces", {})
        if not raw_if and isinstance(wf.get("interfaces"), list):
            interfaces = {str(k): "" for k in wf["interfaces"]}
        else:
            interfaces = {str(k): str(v) for k, v in raw_if.items()}

        # Validate cross-sheet interface edges exist in edge_map
        for iface_id, mapping in interfaces.items():
            if "→" in mapping:
                left, right = mapping.split("→", 1)
                sn = left.split(".", 1)[0].strip()
                dn = right.split(".", 1)[0].strip()
                edge_map.setdefault((sn, dn), []).append(
                    {"id": iface_id, "src": left.strip(), "dst": right.strip(), "kind": "interface"}
                )

        loops = {str(lp["id"]): dict(lp) for lp in wf.get("loops", [])}
        roles = {str(r["id"]): dict(r) for r in wf.get("roles", [])}
        methods = {str(m["id"]): dict(m) for m in wf.get("methods", [])}
        bindings_nodes = {str(k): dict(v) for k, v in bd.get("nodes", {}).items()}
        bindings_actions = {str(k): dict(v) for k, v in bd.get("actions", {}).items()}

        # Verify single-source consistency between workflow.json & bindings.json
        if not nodes:
            raise WorkflowError("workflow.json defines zero nodes")
        if bindings_nodes and set(nodes) != set(bindings_nodes):
            # Some specs include external sheet helper nodes; require all bound nodes exist.
            unknown = set(bindings_nodes) - set(nodes)
            if unknown:
                raise WorkflowError(f"bindings.json references unknown nodes: {sorted(unknown)}")

        return cls(
            arch_dir=base,
            version=str(wf.get("version", "")),
            schema=str(wf.get("schema", "")),
            nodes=nodes,
            edges=tuple(edges_list),
            edge_map=edge_map,
            interfaces=interfaces,
            loops=loops,
            roles=roles,
            methods=methods,
            gates=dict(wf.get("gates", {})),
            branches=dict(wf.get("branches", {})),
            bindings_nodes=bindings_nodes,
            bindings_actions=bindings_actions,
            contract=dict(ct),
        )

    @property
    def binding_fields(self) -> tuple[str, ...]:
        return tuple(self.contract.get("binding", ["project", "target", "task", "round", "version"]))

    @property
    def host_only_posts(self) -> frozenset[str]:
        return frozenset(self.contract.get("host_only", ["P8", "P9"]))

    @property
    def role_to_posts(self) -> dict[str, tuple[str, ...]]:
        return {str(k): tuple(v) for k, v in self.contract.get("roles", {}).items()}

    @property
    def post_to_role(self) -> dict[str, str]:
        out: dict[str, str] = {}
        for role, posts in self.role_to_posts.items():
            for post in posts:
                out[post] = role
        return out

    @property
    def states(self) -> dict[str, frozenset[str]]:
        raw = self.contract.get("states", {})
        return {str(k): frozenset(v) for k, v in raw.items()}

    @property
    def external_dispatch(self) -> bool:
        return bool(self.contract.get("external_dispatch", False))

    @property
    def auto_publish(self) -> bool:
        return bool(self.contract.get("auto_publish", False))

    def posts_dict(self) -> dict[str, dict[str, Any]]:
        """Normalized P0..P9 dictionary derived straight from workflow.json."""
        conv_hints = {
            "P0": "C0",
            "P1": "C1/C5",
            "P2": "C2",
            "P3": "C2",
            "P4": "C3",
            "P5": "C4",
            "P6": "C4",
            "P7": "C8",
            "P8": "C0",
            "P9": "C0",
        }
        out: dict[str, dict[str, Any]] = {}
        for pid, raw in self.roles.items():
            hard_raw = raw.get("hard", {})
            hard_deps = tuple(hard_raw.keys()) if isinstance(hard_raw, dict) else tuple(hard_raw)
            out[pid] = {
                "name": str(raw.get("name", pid)),
                "conv": conv_hints.get(pid, "C0"),
                "hard": hard_deps,
                "soft": tuple(raw.get("soft", ())),
                "gate": str(raw.get("gate", "")),
                "permission": str(raw.get("permission", "")),
                "output": str(raw.get("output", "")),
                "escalate": str(raw.get("escalate", "")),
                "host_only": pid in self.host_only_posts,
            }
        return out

    def validate_binding(self, binding: dict[str, Any]) -> dict[str, Any]:
        if type(binding) is not dict:
            return {"ok": False, "reason": "BINDING_NOT_DICT"}
        required = set(self.binding_fields)
        if set(binding) != required:
            missing = sorted(required - set(binding))
            extra = sorted(set(binding) - required)
            return {"ok": False, "reason": "BINDING_FIELDS_MISMATCH", "missing": missing, "extra": extra}
        if type(binding.get("round")) is not int or binding["round"] <= 0:
            return {"ok": False, "reason": "INVALID_ROUND"}
        for field in required - {"round"}:
            val = binding.get(field)
            if type(val) is not str or not val.strip():
                return {"ok": False, "reason": f"EMPTY_BINDING_FIELD:{field}"}
        return {"ok": True, "binding": dict(binding)}

    def validate_state(self, domain: str, state: str) -> bool:
        allowed = self.states.get(domain)
        return allowed is not None and state in allowed

    def outgoing_edges(self, node_id: str) -> list[dict[str, Any]]:
        prefix = f"{node_id}."
        return [e for e in self.edges if str(e["src"]).startswith(prefix)]

    def step_transition(
        self, current_node: str, target_node: str, context: dict[str, Any] | None = None
    ) -> dict[str, Any]:
        """Validate a state-machine transition against workflow.json + contract.json."""
        ctx = context or {}
        if current_node not in self.nodes:
            return {"ok": False, "reason": f"UNKNOWN_SOURCE_NODE:{current_node}"}
        if target_node not in self.nodes:
            return {"ok": False, "reason": f"UNKNOWN_TARGET_NODE:{target_node}"}

        if "binding" in ctx:
            bv = self.validate_binding(ctx["binding"])
            if not bv["ok"]:
                return {"ok": False, "reason": bv["reason"]}

        matched = self.edge_map.get((current_node, target_node), [])
        if not matched:
            return {
                "ok": False,
                "reason": f"NO_CONTRACT_EDGE:{current_node}->{target_node}",
                "allowed_targets": sorted(
                    {str(e["dst"]).split(".", 1)[0] for e in self.outgoing_edges(current_node)}
                ),
            }

        target_meta = self.nodes[target_node]
        binding_meta = self.bindings_nodes.get(target_node, {})
        edge_ids = [str(e.get("id", "")) for e in matched]

        # Enforce hard gates on specific canonical nodes
        if target_node in ("E07", "R13") and ctx.get("authors") and ctx.get("reviewer"):
            audit_check = self.verify_non_author_audit(
                authors=list(ctx["authors"]),
                reviewer=str(ctx["reviewer"]),
                reviewer_session=ctx.get("reviewer_session"),
                author_sessions=ctx.get("author_sessions"),
            )
            if not audit_check["ok"]:
                return {"ok": False, "reason": audit_check["reason"], "edge_ids": edge_ids}

        if target_node in ("E15", "E16") and ctx.get("auto_publish") is True:
            return {"ok": False, "reason": "AUTO_PUBLISH_FORBIDDEN", "edge_ids": edge_ids}

        if target_node == "E16":
            dg = self.verify_delivery_gate(
                audit_passed=bool(ctx.get("audit_passed", False)),
                owner_grant=ctx.get("owner_grant"),
            )
            if not dg["allowed"]:
                return {"ok": False, "reason": dg["reason"], "edge_ids": edge_ids}

        return {
            "ok": True,
            "from": current_node,
            "to": target_node,
            "edge_ids": edge_ids,
            "target_title": str(target_meta.get("title", target_node)),
            "target_sheet": str(target_meta.get("sheet", "")),
            "posts": list(binding_meta.get("posts", [])),
            "required_action": binding_meta.get("required"),
            "optional_actions": list(binding_meta.get("options", [])),
            "gate": self.gates.get(target_node),
            "external_dispatch": False,
            "auto_publish": False,
        }

    def validate_report_edge(
        self, sender: str, receiver: str, same_project: bool = True
    ) -> dict[str, Any]:
        if not same_project and not ({sender, receiver} <= {"always_on", "P0", "owner"}):
            return {"allowed": False, "reason": "CROSS_PROJECT_SUBLINE_FORBIDDEN"}
        if (sender, receiver) not in ALLOWED_REPORT_EDGES:
            return {"allowed": False, "reason": f"HIERARCHY_BYPASS_FORBIDDEN:{sender}->{receiver}"}
        return {"allowed": True, "reason": "OK"}

    def plan_lines(self, task_spec: dict[str, Any]) -> dict[str, Any]:
        """Decide single_line vs parallel_branches vs audited_major."""
        write_sets: list[set[str]] = [set(ws) for ws in task_spec.get("write_sets", [])]
        needs_audit = bool(task_spec.get("needs_audit", False))
        important = bool(task_spec.get("important_delivery", False))
        swarm_authorized = bool(task_spec.get("swarm_authorized", False))

        has_overlap = False
        for i in range(len(write_sets)):
            for j in range(i + 1, len(write_sets)):
                if write_sets[i] & write_sets[j]:
                    has_overlap = True
                    break
            if has_overlap:
                break

        if len(write_sets) <= 1 or has_overlap:
            mode = "single_line"
            lines = ["C0", "EXEC_SINGLE"] + (["C8"] if (needs_audit or important) else [])
            reason = "WRITE_SET_OVERLAP_KEEP_SINGLE_WRITER" if has_overlap else "LIGHTWEIGHT_SINGLE_DELIVERY"
        elif needs_audit or important:
            mode = "audited_major"
            lines = ["C0", "C1"] + [f"C{i + 2}" for i in range(len(write_sets))] + ["C8"]
            reason = "DISJOINT_WRITES_WITH_INDEPENDENT_P7_AUDIT"
        else:
            mode = "parallel_branches"
            lines = ["C0"] + [f"C{i + 2}" for i in range(len(write_sets))]
            reason = "DISJOINT_WRITES_PARALLEL_OK"

        return {
            "mode": mode,
            "lines": lines,
            "singleWriterViolated": has_overlap,
            "swarmDispatched": swarm_authorized and mode != "single_line",
            "requiresAudit": mode == "audited_major" or needs_audit or important,
            "autoPublish": self.auto_publish,
            "reason": reason,
        }

    def two_stage_join(
        self,
        drafts: list[dict[str, Any]],
        actual_contract: dict[str, Any],
        binding: dict[str, Any],
    ) -> dict[str, Any]:
        """Stage 1 drafts are provisional (counted=False); Stage 2 repairs ONLY mismatched branches."""
        bv = self.validate_binding(binding)
        if not bv["ok"]:
            return {
                "state": "blocked",
                "counted": False,
                "reason": bv["reason"],
                "verifiedBranches": [],
                "repairBranches": [],
                "readyForP7Audit": False,
                "autoPublish": False,
            }

        repaired: list[dict[str, Any]] = []
        verified: list[str] = []
        for draft in drafts:
            bid = str(draft.get("branchId", ""))
            status = str(draft.get("status", "provisional"))
            if status == "provisional" and not draft.get("assumptions"):
                return {
                    "state": "missing_scope",
                    "counted": False,
                    "reason": f"PROVISIONAL_MISSING_ASSUMPTIONS:{bid}",
                    "verifiedBranches": [],
                    "repairBranches": [],
                    "readyForP7Audit": False,
                    "autoPublish": False,
                }
            if draft.get("binding") != binding:
                repaired.append({"branchId": bid, "action": "REBIND_REQUIRED", "owner": draft.get("owner")})
                continue
            assumptions = draft.get("assumptions", {})
            diffs = [
                f"{k}:{assumptions[k]}!={actual_contract.get(k)}"
                for k in assumptions
                if actual_contract.get(k) != assumptions[k]
            ]
            if diffs:
                repaired.append(
                    {
                        "branchId": bid,
                        "action": "REPAIR_SINGLE_BRANCH",
                        "owner": draft.get("owner"),
                        "discardCost": draft.get("discard_cost", "low"),
                        "diffs": diffs,
                    }
                )
            else:
                verified.append(bid)

        if repaired:
            return {
                "state": "repair",
                "counted": False,
                "verifiedBranches": verified,
                "repairBranches": repaired,
                "readyForP7Audit": False,
                "autoPublish": False,
            }
        return {
            "state": "ready_to_verify",
            "counted": True,
            "verifiedBranches": verified,
            "repairBranches": [],
            "readyForP7Audit": True,
            "autoPublish": False,
        }

    def verify_non_author_audit(
        self,
        authors: list[str],
        reviewer: str,
        reviewer_session: str | None = None,
        author_sessions: list[str] | None = None,
    ) -> dict[str, Any]:
        norm_authors = {a.strip().casefold() for a in authors if isinstance(a, str) and a.strip()}
        if reviewer.strip().casefold() in norm_authors:
            return {"ok": False, "state": "review_conflict", "reason": "AUTHOR_CANNOT_SELF_AUDIT"}
        if reviewer_session and author_sessions:
            if reviewer_session in set(author_sessions):
                return {"ok": False, "state": "review_conflict", "reason": "SAME_SESSION_CANNOT_SELF_AUDIT"}
        return {"ok": True, "state": "audit_accepted", "post": "P7", "conv": "C8"}

    def verify_delivery_gate(
        self, audit_passed: bool, owner_grant: dict[str, Any] | None
    ) -> dict[str, Any]:
        if not audit_passed:
            return {"allowed": False, "state": "wait_review", "reason": "P7_AUDIT_NOT_PASSED", "autoPublish": False}
        if not owner_grant or owner_grant.get("approved") is not True:
            return {
                "allowed": False,
                "state": "missing_permission",
                "reason": "AUDIT_DOES_NOT_SUBSTITUTE_FOR_OWNER_GRANT",
                "autoPublish": False,
            }
        return {"allowed": True, "state": "verified", "post": "P9", "autoPublish": False}

    def summary(self) -> dict[str, Any]:
        return {
            "schema": self.schema,
            "version": self.version,
            "node_count": len(self.nodes),
            "edge_count": len(self.edges),
            "interface_ids": sorted(self.interfaces),
            "loop_count": len(self.loops),
            "role_count": len(self.roles),
            "method_count": len(self.methods),
            "gate_count": len(self.gates),
            "branch_types": sorted(self.branches),
            "bound_node_count": len(self.bindings_nodes),
            "action_count": len(self.bindings_actions),
            "external_dispatch": self.external_dispatch,
            "auto_publish": self.auto_publish,
        }
