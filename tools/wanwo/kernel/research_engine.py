"""V9.1 R01-R24 Research Method Router (M01-M11) & Runtime Anomaly Pivot Engine.

Reads M01-M11 definitions straight from WorkflowSpec (`workflow.json`), supports
`D-*` domain extensions without overwriting built-in methods, enforces R03/R10
compliance partitioning, R19-R24 ordered triage, and R14/B33 zero-result audits.
"""
from __future__ import annotations

from typing import Any

from .workflow_engine import WorkflowSpec

VALID_RISKS = frozenset(
    {"confounding", "multiplicity", "drift", "selection", "dependence", "interpretation"}
)
VALID_CONSTRAINTS = frozenset(
    {"no_intervention", "no_randomization", "fixed_sample", "no_independent_source"}
)
TRIAGE_ORDER = ("measurement", "implementation", "assumptions", "method_and_goal_boundary")

_METHOD_META: dict[str, dict[str, Any]] = {
    "M01": {"manipulable": False, "questions": {"explore", "anomaly"}},
    "M02": {"manipulable": False, "questions": {"theory", "proof"}},
    "M03": {"manipulable": False, "questions": {"causal_obs", "association"}},
    "M04": {"manipulable": True, "questions": {"causal_exp", "ablation"}},
    "M05": {"manipulable": True, "requires_sequential_plan": True, "questions": {"sequential", "adaptive"}},
    "M06": {"manipulable": False, "questions": {"simulation", "numerical"}},
    "M07": {"manipulable": False, "questions": {"measurement", "calibration"}},
    "M08": {"manipulable": False, "questions": {"synthesis", "meta"}},
    "M09": {"manipulable": False, "questions": {"qualitative", "case"}},
    "M10": {"manipulable": False, "questions": {"mixed"}},
    "M11": {"manipulable": False, "questions": {"reproduction", "verification"}},
}


def methods_registry(spec: WorkflowSpec) -> dict[str, dict[str, Any]]:
    """Build M01..M11 registry from workflow.json with routing metadata."""
    out: dict[str, dict[str, Any]] = {}
    for mid, raw in spec.methods.items():
        meta = _METHOD_META.get(mid, {})
        face = raw.get("face", [])
        questions = set(raw.get("questions", [])) | set(meta.get("questions", set()))
        out[mid] = {
            "id": mid,
            "name": str(raw.get("name", mid)),
            "questions": questions,
            "sources": list(raw.get("sources", [])),
            "manipulable": bool(meta.get("manipulable", False)),
            "requires_sequential_plan": bool(meta.get("requires_sequential_plan", False)),
            "evidence": str(face[3]) if len(face) >= 4 else "",
        }
    return out


def route_methods(
    spec: WorkflowSpec,
    request: dict[str, Any],
    extra_methods: list[dict[str, Any]] | None = None,
) -> dict[str, Any]:
    """R03 / R04 / R05 / R10 / R11 compliance + manipulability + method combination router."""
    questions = set(request.get("questions", []))
    sources = list(request.get("sources", []))
    checks = request.get("checks", {})
    manipulable = bool(request.get("manipulable", False))
    constraints = set(request.get("constraints", []))
    budget = str(request.get("budget", "adequate"))
    risks = set(request.get("risks", []))
    has_seq_plan = bool(request.get("sequential_plan", False))

    if risks - VALID_RISKS:
        raise ValueError(f"Unknown risks: {sorted(risks - VALID_RISKS)}")
    if constraints - VALID_CONSTRAINTS:
        raise ValueError(f"Unknown constraints: {sorted(constraints - VALID_CONSTRAINTS)}")

    registry = methods_registry(spec)
    for ext in extra_methods or []:
        eid = str(ext.get("id", ""))
        if not eid.startswith("D-") or eid in registry:
            raise ValueError(f"Domain extension must use unique D-* id: {eid}")
        registry[eid] = dict(ext)

    compliant_sources: list[str] = []
    restricted_sources: list[dict[str, Any]] = []
    for src in sources:
        sc = checks.get(src, {})
        ok = sc.get("safety") is True and sc.get("ethics") is True and sc.get("authority") is True
        if ok:
            compliant_sources.append(src)
        else:
            restricted_sources.append({"source": src, "node": "R10_PAUSED_RESTRICTED"})

    if budget == "none" or not compliant_sources:
        return {
            "ok": False,
            "node": "R10_PAUSED_RESTRICTED",
            "compliantSources": compliant_sources,
            "restrictedSources": restricted_sources,
            "candidates": [],
            "nonIntervention": False,
            "controls": [],
            "uniformScoreForbidden": True,
            "parentGoalKept": True,
        }

    cannot_intervene = not manipulable or ("no_intervention" in constraints) or ("no_randomization" in constraints)
    candidates: list[dict[str, Any]] = []
    excluded: list[dict[str, Any]] = []
    for mid, meta in registry.items():
        if questions and not (questions & set(meta.get("questions", set()))):
            continue
        if meta.get("manipulable") and cannot_intervene:
            excluded.append({"id": mid, "reason": "NOT_MANIPULABLE"})
            continue
        if meta.get("requires_sequential_plan") and not has_seq_plan:
            excluded.append({"id": mid, "reason": "MISSING_SEQUENTIAL_PLAN"})
            continue
        candidates.append({"id": mid, "name": meta.get("name", mid), "evidence": meta.get("evidence", "")})

    controls: list[str] = []
    if "confounding" in risks:
        controls.append("DAG_SENSITIVITY_ANALYSIS")
    if "multiplicity" in risks:
        controls.append("ALPHA_SPENDING_OR_FDR_CONTROL")
    if "drift" in risks:
        controls.append("TEMPORAL_HOLDOUT_REBASELINE")
    if "selection" in risks:
        controls.append("NEGATIVE_AND_ZERO_RESULT_LEDGER")
    if "dependence" in risks:
        controls.append("CLUSTER_BLOCK_SPLIT")
    if "interpretation" in risks:
        controls.append("COUNTEREXAMPLE_AND_CONTEXT_NOTE")
    if "no_independent_source" in constraints:
        controls.append("FLAG_SINGLE_SOURCE_LIMITATION")
    if "fixed_sample" in constraints:
        controls.append("NO_POST_HOC_SAMPLE_PEEKING")

    non_intervention = cannot_intervene and any(c["id"] in ("M03", "M01", "M08", "M09") for c in candidates)
    return {
        "ok": bool(candidates),
        "node": "R11_NON_INTERVENTION" if non_intervention else "R05_ROUTE_METHODS",
        "compliantSources": compliant_sources,
        "restrictedSources": restricted_sources,
        "candidates": candidates,
        "excluded": excluded,
        "nonIntervention": non_intervention,
        "controls": controls,
        "uniformScoreForbidden": True,
        "parentGoalKept": True,
    }


def triage_and_pivot(spec: WorkflowSpec, signal_event: dict[str, Any]) -> dict[str, Any]:
    """R19-R24 runtime anomaly triage & discriminating mini-trial decision."""
    allowed_signals = set(spec.contract.get("signals", []))
    signal = str(signal_event.get("signal", ""))
    if signal not in allowed_signals:
        raise ValueError(f"Unsupported runtime signal: {signal}")

    diag = signal_event.get("diagnosis", {})
    budget_remaining = float(signal_event.get("budgetRemaining", 0.0))
    baseline_changed = bool(signal_event.get("baselineChanged", False))
    reused_evidence = bool(signal_event.get("reusedDiagnosticEvidenceForCheck", False))
    no_novelty_hits = bool(signal_event.get("searchNoHits", False))
    hypotheses = list(signal_event.get("discriminatingHypotheses", []))

    first_fault: str | None = None
    for stage in TRIAGE_ORDER:
        if diag.get(stage) is False:
            first_fault = stage
            break

    if reused_evidence:
        return {
            "ok": False,
            "node": "R23_REJECT_REUSED_EVIDENCE",
            "signal": signal,
            "decision": "blocked_reuse",
            "reason": "DIAGNOSTIC_EVIDENCE_CANNOT_DOUBLE_AS_CONFIRMATION",
            "parentGoalKept": True,
            "noveltyClaimAllowed": False,
        }

    if baseline_changed or signal == "baseline_advanced":
        return {
            "ok": True,
            "node": "R23_REBASELINE_REQUIRED",
            "signal": signal,
            "decision": "rebaseline",
            "reason": "NEW_VERSION_COMPARISON_REQUIRED_NOT_BREAKTHROUGH",
            "claimBreakthroughAllowed": False,
            "parentGoalKept": True,
            "noveltyClaimAllowed": False if no_novelty_hits else None,
        }

    if first_fault in ("measurement", "implementation"):
        return {
            "ok": True,
            "node": "R20_FIX_BEFORE_HYPOTHESIS",
            "signal": signal,
            "triageFirstFault": first_fault,
            "decision": "repair_pipeline",
            "reason": f"FIX_{first_fault.upper()}_BEFORE_CHANGING_HYPOTHESIS",
            "parentGoalKept": True,
            "noveltyClaimAllowed": False if no_novelty_hits else None,
        }

    if budget_remaining <= 0 or not hypotheses:
        return {
            "ok": True,
            "node": "R24_ARCHIVE_INCONCLUSIVE",
            "signal": signal,
            "decision": "inconclusive",
            "reason": "INSUFFICIENT_BUDGET_OR_NO_DISCRIMINATING_TEST",
            "parentGoalKept": True,
            "noveltyClaimAllowed": False if no_novelty_hits else None,
        }

    return {
        "ok": True,
        "node": "R22_PARALLEL_MINI_TRIALS",
        "signal": signal,
        "triageOrder": list(TRIAGE_ORDER),
        "decision": "pivot",
        "miniTrialCount": len(hypotheses),
        "isolatedWriteSetsRequired": True,
        "parentGoalKept": True,
        "noveltyClaimAllowed": False if no_novelty_hits else None,
    }


def audit_archive_completeness(spec: WorkflowSpec, bundle: dict[str, Any]) -> dict[str, Any]:
    """R14 / B33 completeness audit: zero & negative results MUST be recorded."""
    _ = spec  # Reserved for future contract-driven checklist extensions.
    missing: list[str] = []
    if not bundle.get("plannedRuns"):
        missing.append("plannedRuns")
    if "observedOutcomes" not in bundle:
        missing.append("observedOutcomes")
    if "negativeOrZeroResults" not in bundle or not isinstance(bundle["negativeOrZeroResults"], list):
        missing.append("negativeOrZeroResults")
    if "deviations" not in bundle:
        missing.append("deviations")
    if bundle.get("hasZeroResultRun") is True and len(bundle.get("negativeOrZeroResults", [])) == 0:
        missing.append("missing_zero_result_record")

    if missing:
        return {
            "ok": False,
            "node": "R14_B33_BACKFILL_MISSING",
            "missingItems": missing,
            "backfillOnly": True,
            "fabricateAllowed": False,
            "handoffX02Allowed": False,
        }
    return {
        "ok": True,
        "node": "R14_COMPLETE_TO_X02",
        "missingItems": [],
        "handoffX02Allowed": True,
        "auditPassedStillRequired": True,
        "autoPublish": False,
    }
