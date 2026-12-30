"""Unit tests for the portable WanwoKernel v3.0 package."""
from __future__ import annotations

import hashlib
from pathlib import Path
import sys
import tempfile
import time
import unittest

ROOT = Path(__file__).resolve().parents[1]
if str(ROOT) not in sys.path:
    sys.path.insert(0, str(ROOT))

from kernel import (  # noqa: E402
    Grant,
    Ledger,
    Order,
    Record,
    Refused,
    WanwoKernel,
    WorkflowSpec,
    assemble_step_order,
    audit_archive_completeness,
    check_public_cleanliness,
    choose_route,
    consolidate_decisions,
    diagnose,
    evaluate_alignment,
    handoff_digest,
    isolated_evaluate,
    project_work_map,
    recall,
    route_methods,
    select_early_branches,
    simulate_schedule,
    triage_and_pivot,
)

ARCH_DIR = ROOT / "architecture"


def _sample_fixture() -> dict:
    return {
        "version": "v1",
        "slots": 3,
        "contract": {"id": "contract", "owner": "lead", "path": "contract.json", "duration": 4},
        "merge": {"id": "merge", "owner": "integrator", "path": "final.out", "duration": 2},
        "branches": [
            {
                "id": "notes",
                "owner": "w1",
                "path": "notes.md",
                "duration": 3,
                "check": 1,
                "discard_cost": 1,
                "assumption": "two-col",
                "assumed_version": "v1",
            },
            {
                "id": "stub",
                "owner": "w2",
                "path": "stub.py",
                "duration": 4,
                "check": 1,
                "discard_cost": 2,
                "assumption": "json-rpc",
                "assumed_version": "v1",
            },
        ],
        "host": {
            "topic": True,
            "version": "v1",
            "grants": {"contract": "lead", "notes": "w1", "notes_dup": "w2", "stub": "w2", "merge": "integrator"},
            "paths": {
                "contract": "contract.json",
                "notes": "notes.md",
                "notes_dup": "notes.md",
                "stub": "stub.py",
                "merge": "final.out",
            },
            "revoked": [],
            "revoke_at": {},
        },
        "intake_probes": [
            {"id": "notes_dup", "owner": "w2", "path": "./NOTES.md", "duration": 1},
            {"id": "unauth", "owner": "nobody", "path": "unauth.txt", "duration": 1},
        ],
        "scenarios": {
            "baseline": {"slots": 3, "versions": {"notes": "v1", "stub": "v1"}},
            "mismatch": {"slots": 3, "versions": {"notes": "v1", "stub": "v2"}},
        },
    }


def _alignment_fixture() -> dict:
    key = {"project": "demo", "target": "local", "task": "card", "round": 1, "version": "v2"}
    intent = {
        "goal": "organize sample",
        "deliverable": "local draft",
        "boundary": "synthetic only",
        "acceptance": "verifiable",
        "assumptions": [],
    }
    current = {
        "binding": key.copy(),
        "intent": intent.copy(),
        "mode": "execute",
        "stop": False,
        "resume": False,
        "role": "executor",
        "owner": "line-a",
        "critical": False,
        "reversible": True,
    }
    row = {
        "binding": key.copy(),
        "revision": 2,
        "readable": True,
        "role": "executor",
        "owner": "line-a",
        "in_flight": [],
        "evidence": ["ev-2"],
        "pending": ["check"],
        "intent": intent.copy(),
    }
    host = {
        "binding": key.copy(),
        "role": "executor",
        "writers": ["line-a"],
        "current": True,
        "permit": {
            "source": "owner",
            "decision": "allow",
            "project": "demo",
            "target": "local",
            "action": "local_draft",
        },
    }
    return {"current": current, "history": [row], "host": host, "now": 100}


class KernelV3Tests(unittest.TestCase):
    def test_01_public_cleanliness(self) -> None:
        res = check_public_cleanliness(ROOT / "kernel")
        self.assertTrue(res["ok"], f"Cleanliness findings: {res['findings']}")
        self.assertGreaterEqual(res["scanned_files"], 9)

    def test_02_workflow_spec_and_guards(self) -> None:
        spec = WorkflowSpec.load(ARCH_DIR)
        summary = spec.summary()
        self.assertEqual(summary["node_count"], 50)
        self.assertEqual(summary["edge_count"], 73)
        self.assertEqual(summary["method_count"], 11)
        self.assertFalse(summary["external_dispatch"])
        self.assertFalse(summary["auto_publish"])

        self.assertTrue(spec.validate_report_edge("C8", "P0")["allowed"])
        self.assertFalse(spec.validate_report_edge("C8", "owner")["allowed"])
        self.assertFalse(spec.validate_report_edge("C2", "P0", same_project=False)["allowed"])

        tr_ok = spec.step_transition("E01", "E02")
        self.assertTrue(tr_ok["ok"])
        self.assertFalse(tr_ok["auto_publish"])
        tr_bad = spec.step_transition("E01", "E16")
        self.assertFalse(tr_bad["ok"])
        self.assertFalse(spec.verify_non_author_audit(["alice"], "ALICE")["ok"])
        self.assertFalse(spec.verify_delivery_gate(True, None)["allowed"])
        self.assertTrue(spec.verify_delivery_gate(True, {"approved": True})["allowed"])

        # Two-stage join repairs ONLY the mismatched branch
        binding = {"project": "p", "target": "t", "task": "k", "round": 1, "version": "v1"}
        drafts = [
            {"branchId": "b1", "owner": "w1", "status": "provisional", "binding": binding, "assumptions": {"api": "v1"}},
            {"branchId": "b2", "owner": "w2", "status": "provisional", "binding": binding, "assumptions": {"api": "v2"}},
        ]
        join = spec.two_stage_join(drafts, {"api": "v1"}, binding)
        self.assertEqual(join["state"], "repair")
        self.assertFalse(join["counted"])
        self.assertEqual(join["verifiedBranches"], ["b1"])
        self.assertEqual([r["branchId"] for r in join["repairBranches"]], ["b2"])

    def test_03_alignment_and_cross_process_recovery(self) -> None:
        fx = _alignment_fixture()
        self.assertEqual(evaluate_alignment(**fx)["state"], "ready")

        fx_align = _alignment_fixture()
        fx_align["current"]["mode"] = "align_only"
        self.assertEqual(evaluate_alignment(**fx_align)["state"], "wait_alignment")

        fx_stop = _alignment_fixture()
        fx_stop["current"]["stop"] = True
        self.assertEqual(evaluate_alignment(**fx_stop)["state"], "stopped")

        fx_rec = _alignment_fixture()
        fx_rec["current"]["resume"] = True
        fx_rec["current"].pop("role")
        fx_rec["current"].pop("owner")
        fx_rec["history"].append(dict(fx_rec["history"][0], revision=3, readable=False))
        res_iso = isolated_evaluate(fx_rec)
        self.assertEqual(res_iso["state"], "ready")
        self.assertEqual(res_iso["revision"], 2)
        self.assertFalse(res_iso["completed"])

        fx_lost = _alignment_fixture()
        fx_lost["current"]["resume"] = True
        fx_lost["history"][0]["in_flight"] = ["call-9"]
        self.assertEqual(evaluate_alignment(**fx_lost)["state"], "reconcile")

        fx_hist_grant = _alignment_fixture()
        fx_hist_grant["current"]["resume"] = True
        fx_hist_grant["history"][0]["permit"] = fx_hist_grant["host"].pop("permit")
        self.assertEqual(evaluate_alignment(**fx_hist_grant)["state"], "blocked")

    def test_04_scheduler_and_selector(self) -> None:
        fx = _sample_fixture()
        wait_res = simulate_schedule(fx, "baseline", "wait")
        early_res = simulate_schedule(fx, "baseline", "early")
        self.assertEqual(early_res["status"], "merged")
        self.assertLessEqual(early_res["total"], wait_res["total"])
        self.assertGreaterEqual(early_res["conflict_rejections"], 1)
        self.assertGreaterEqual(early_res["permission_rejections"], 1)

        mm = simulate_schedule(fx, "mismatch", "early")
        self.assertEqual(mm["status"], "merged")
        self.assertIn("stub", mm["discarded"])
        self.assertNotIn("notes", mm["discarded"])

        # Simultaneous revocation wins over merge completion
        fx_rev = _sample_fixture()
        fx_rev["host"]["revoke_at"] = {"stub": 1}
        rev_res = simulate_schedule(fx_rev, "baseline", "wait")
        self.assertEqual(rev_res["status"], "blocked")

        sel = select_early_branches(fx, capacities=(2, 3), max_slip=10)
        self.assertTrue(sel["ok"])
        self.assertIn("2", sel["capacities"])

    def test_05_handoff_four_state_ledger(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            db_path = Path(tmp) / "handoff.sqlite"
            order = Order(
                version=1,
                project="demo",
                task="task-a",
                round=1,
                action="mock-put",
                resource="res-a",
                input_sha256=handoff_digest({"x": 1}),
                source="coord",
                target="worker-a",
                call="call-1",
                scope="local-only",
            )
            with Ledger(str(db_path)) as db:
                self.assertEqual(diagnose(db, order, "disconnect")["state"], "NO_RECORD")
                grant = Grant(order.binding, True, int(time.time()) + 300)
                receipt = db.register(order, grant, sender="coord")
                self.assertEqual(diagnose(db, order, "Reconnecting 5/5")["state"], "LOCAL_EFFECT_FOUND")
                self.assertFalse(diagnose(db, order, "Reconnecting 5/5")["automatic_retry"])
                with self.assertRaises(Refused):
                    db.register(order, grant, sender="coord")
                db.acknowledge(order, receipt, observed_issuer="worker-a")
                self.assertEqual(diagnose(db, order, "resume")["state"], "ACK_VERIFIED")

            ext = Order(
                version=1,
                project="demo",
                task="task-b",
                round=1,
                action="external-observation",
                resource="res-b",
                input_sha256=handoff_digest({"y": 2}),
                source="coord",
                target="ext-host",
                call="call-2",
                scope="read-only",
            )
            with Ledger(str(db_path)) as db:
                db.register(ext, Grant(ext.binding, True, int(time.time()) + 300), sender="coord")
                self.assertEqual(diagnose(db, ext, "disconnect")["state"], "RECONCILE_ONLY")

    def test_06_assign_and_router(self) -> None:
        spec = WorkflowSpec.load(ARCH_DIR)
        now = 1_000
        req = {
            "task": "t1",
            "role": "execute",
            "actor": "worker-a",
            "author": "worker-a",
            "data": "public",
            "tools": ["read"],
            "mode": "offline",
            "risk": "low",
            "difficulty": "simple",
            "profile": "agy",
        }
        grant = {**req, "approved": True, "expires_at": now + 60}
        caps = [
            {
                "harness": "agy",
                "model": "gemini-4-neon-medium",
                "version": "gemini-4-neon-medium",
                "effort": "medium",
                "available": True,
                "observed_at": now - 10,
                "expires_at": now + 60,
                "no_paid": True,
                "quota": [
                    {"bucket": "agy-weekly", "remaining_pct": 80, "reset_at": now + 3600},
                    {"bucket": "agy-short", "remaining_pct": 50, "reset_at": now + 600},
                ],
                "tools": ["read"],
                "modes": ["offline"],
            }
        ]
        choice = choose_route(req, caps, grant, now)
        self.assertEqual(choice["reason"], "eligible")
        self.assertFalse(choice["dispatch"])

        # Missing one AGY quota window denies
        bad_caps = [dict(caps[0], quota=[caps[0]["quota"][0]])]
        self.assertEqual(choose_route(req, bad_caps, grant, now)["reason"], "budget")

        # Self-review denied
        audit_req = dict(req, role="audit", profile="astra", data="redacted", risk="high")
        audit_grant = {**audit_req, "approved": True, "expires_at": now + 60}
        self.assertEqual(choose_route(audit_req, caps, audit_grant, now)["reason"], "self_review")

        job = {
            "project": "demo",
            "target": "local",
            "task": "t1",
            "round": 1,
            "version": "v1",
            "node": "E26",
            "post": "P5",
            "options": [],
            "actor": "worker-a",
            "profile": "agy",
        }
        scope = {
            "binding": job.copy(),
            "state": "ready",
            "read_only": True,
            "authors": ["worker-a"],
            "available": ["read", "fields"],
        }
        pkt = assemble_step_order(spec, job, scope, req, choice)
        self.assertEqual(pkt["status"], "prepared")
        self.assertFalse(pkt["grants_authority"])

    def test_07_research_engine(self) -> None:
        spec = WorkflowSpec.load(ARCH_DIR)
        r = route_methods(
            spec,
            {
                "questions": ["causal_exp", "causal_obs"],
                "sources": ["ok_src", "bad_src"],
                "checks": {
                    "ok_src": {"safety": True, "ethics": True, "authority": True},
                    "bad_src": {"safety": True, "ethics": False, "authority": True},
                },
                "manipulable": False,
                "constraints": ["no_intervention"],
                "risks": ["confounding"],
            },
        )
        self.assertTrue(r["ok"])
        self.assertEqual(r["node"], "R11_NON_INTERVENTION")
        self.assertEqual(len(r["restrictedSources"]), 1)

        pv = triage_and_pivot(
            spec,
            {
                "signal": "plateau",
                "diagnosis": {"measurement": False, "implementation": True},
                "budgetRemaining": 5,
            },
        )
        self.assertEqual(pv["decision"], "repair_pipeline")

        pv_reuse = triage_and_pivot(
            spec,
            {"signal": "unexpected_good", "reusedDiagnosticEvidenceForCheck": True},
        )
        self.assertEqual(pv_reuse["decision"], "blocked_reuse")

        arch = audit_archive_completeness(
            spec,
            {
                "plannedRuns": ["r1"],
                "observedOutcomes": ["zero"],
                "negativeOrZeroResults": [],
                "deviations": [],
                "hasZeroResultRun": True,
            },
        )
        self.assertFalse(arch["ok"])
        self.assertEqual(arch["node"], "R14_B33_BACKFILL_MISSING")

    def test_08_blueprint_and_decisions(self) -> None:
        proof1 = hashlib.sha256(b"p1").hexdigest()
        plan = {
            "schema": "work-map/1",
            "project": "demo",
            "version": "vone",
            "lines": [
                {"id": "lead", "label": "Lead", "parent": None},
                {"id": "build", "label": "Build", "parent": "lead"},
            ],
            "milestones": [
                {"id": "m1", "label": "First", "line": "build", "round": 1},
                {"id": "m2", "label": "Second", "line": "build", "round": 2},
            ],
            "edges": [{"source": "m1", "target": "m2", "kind": "gate"}],
        }
        facts = {
            "project": "demo",
            "version": "vone",
            "reviews": [
                {"id": "m1", "round": 1, "author": "build", "reviewer": "lead", "decision": "passed", "proof": proof1, "at": 10, "expires": 100}
            ],
        }
        proj = project_work_map(plan, facts, now=50)
        self.assertEqual(proj["verified_ratio"], "1/2")

        facts_bad = {
            "project": "demo",
            "version": "vone",
            "reviews": [
                {"id": "m1", "round": 1, "author": "build", "reviewer": "lead", "decision": "revoked", "proof": proof1, "at": 10, "expires": 100}
            ],
        }
        proj_bad = project_work_map(plan, facts_bad, now=50)
        states = {n["id"]: n["state"] for n in proj_bad["nodes"]}
        self.assertEqual(states, {"m1": "revoked", "m2": "blocked"})

        # Consolidate duplicate subject across different IDs holds BOTH
        now = 2_000_000_000
        dplan = {
            "project": "demo",
            "version": "vone",
            "lines": [
                {"id": "lead", "parent": None, "label": "Lead"},
                {"id": "build", "parent": "lead", "label": "Build"},
            ],
            "milestones": [{"id": "make", "line": "build", "round": 1, "label": "Make"}],
        }
        base_req = {
            "project": "demo",
            "version": "vone",
            "line": "build",
            "to": "lead",
            "milestone": "make",
            "round": 1,
            "action": "compare",
            "scope": "sandbox",
            "object": "alpha",
            "reason": "chk",
            "evidence": "ev",
            "reversible": True,
            "platform_ok": True,
        }
        host = {
            "project": "demo",
            "version": "vone",
            "lead": "lead",
            "confirmed": True,
            "expires_at": now + 600,
            "identity": {"project": "demo", "version": "vone", "line": "lead", "confirmed": True, "expires_at": now + 600},
            "lines": [{"id": "lead", "parent": None}, {"id": "build", "parent": "lead"}],
            "milestones": [{"id": "make", "line": "build", "round": 1}],
            "requests": [dict(base_req, id="req-a"), dict(base_req, id="req-b")],
            "decisions": [],
        }
        dec = consolidate_decisions(dplan, host, now=now)
        self.assertTrue(dec["ok"])
        self.assertEqual(len(dec["blocked"]), 2)
        self.assertEqual(dec["blocked"][0]["reasons"], ["conflicting_subject"])

    def test_09_memory_guard_and_facade(self) -> None:
        recs = [
            Record("r1", "k", "src-1", ((0, "old"),), 1, 1, "s"),
            Record("r2", "k", "src-2", ((0, "revoked"),), 1, 5, "s", state="revoked"),
        ]
        # Disabled does not inspect records
        self.assertEqual(recall(object(), "k", enabled=False).status, "disabled")
        res = recall(recs, "k", enabled=True, scope="s", at=10)
        self.assertEqual(res.status, "inactive")
        self.assertFalse(res.grants_permission)

        wk = WanwoKernel(ARCH_DIR)
        st = wk.status()
        self.assertTrue(st["ok"])
        self.assertTrue(st["public_clean"]["ok"])
        rows = wk.to_board_rows(handoff_summary={"total_orders": 2, "acked_orders": 2})
        self.assertEqual(len(rows), 2)
        manifest = wk.export_migration_manifest()
        self.assertEqual(manifest["attribution"], "Synapse_Ikaros")
        self.assertTrue(manifest["cleanliness"]["ok"])


if __name__ == "__main__":
    unittest.main()
