"""Wanwo R002 offline reference evaluator, adapted for AgentSoul.

From the project's Wanwo research protocol and standard-library implementation.
Public interfaces here only accept inputs supplied explicitly by the operator.
No installed AGS profile, live cluster, private memory, outgoing request, model,
or project state is needed. Dry fixtures are not experimental observations.
"""

from __future__ import annotations

import argparse
import csv
import hashlib
import json
import math
import pathlib
import sys
import tempfile
from dataclasses import asdict, dataclass
from typing import Any

WANWO_SCHEMA = "agentsoul-wanwo-cluster/1.0"


def canonical_digest(value: Any) -> str:
    raw = json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=True)
    return hashlib.sha256(raw.encode("utf-8")).hexdigest()


EVAL_P0_SCHEMA = "agentsoul-wanwo-r002-eval-p0/1.0"
DEFAULT_FRACTIONS: tuple[float, ...] = (0.125, 0.25, 0.5, 0.75, 0.95)
E_VALUE_CUTOFF = 20.0  # One-sided alpha = 0.05 (Markov bound)

# ---------------------------------------------------------------------------
# 1. Exact CSV Contracts (Matching Codex Data Dictionary & Templates)
# ---------------------------------------------------------------------------
TERMINAL_COLUMNS: tuple[str, ...] = (
    "stage", "domain", "block_id", "panel", "blind_arm_id", "item_id", "seed_id",
    "arm_snapshot_sha256", "holdout_commit", "score", "status", "reason",
    "iso_time_utc", "elapsed_ms", "input_tokens", "generated_tokens",
    "model_calls", "tool_calls", "cpu_s", "gpu_s", "cost_usd",
    "actual_route_id", "scorer_sha256", "receipt_id",
)
TERMINAL_PK: tuple[str, ...] = (
    "stage", "domain", "block_id", "panel", "blind_arm_id", "item_id", "seed_id",
)

LINEAGE_COLUMNS: tuple[str, ...] = (
    "experiment_id", "block_id", "arm_id", "epoch", "purpose", "parent_id",
    "artifact_id", "editor_id", "history_sha256", "dev_manifest_sha256",
    "slot_id", "candidate_id", "dev_score", "outcome", "rollback_target_id",
    "author_family", "judge_family", "resource_ledger_id", "ticket_id",
    "bundle_id", "receipt_id", "invalidates_id",
)
LINEAGE_PK: tuple[str, ...] = (
    "experiment_id", "block_id", "arm_id", "epoch", "purpose", "slot_id",
)

COST_COLUMNS: tuple[str, ...] = (
    "resource_ledger_id", "block_id", "blind_arm_id", "stage", "attempt_id",
    "charge_category", "device_class", "price_schedule_id", "input_tokens",
    "generated_tokens", "cached_tokens", "calls", "tool_calls", "cpu_s",
    "gpu_s", "wall_s", "cost_usd", "provider_reported", "overrun", "receipt_id",
)
COST_PK: tuple[str, ...] = ("resource_ledger_id", "attempt_id", "charge_category")

VALID_DOMAINS = frozenset({"memory_update", "algorithmic_repair", "series_forecast"})
VALID_PANELS = frozenset({"new", "retention", "common_parent", "successor"})
VALID_TERMINAL_STATUS = frozenset({
    "scored", "timeout", "over_budget", "refused", "infra_missing", "protocol_invalid",
})
VALID_PURPOSES = frozenset({"build", "validation", "freeze", "transplant", "teach", "replay"})
VALID_OUTCOMES = frozenset({
    "accepted", "rejected", "unchanged", "rolled_back", "partial", "quarantined", "invalid",
})
VALID_CHARGE_CATEGORIES = frozenset({
    "dev_generate", "validation", "retry", "inference", "scoring", "archive", "reverify",
    "开发生成", "验证", "重试", "推理", "评分", "归档", "复验",
})
PRODUCT_ARMS: tuple[str, ...] = ("B", "M", "F", "R1", "R2", "T")
EDITOR_ARMS: tuple[str, ...] = ("P", "U0_P", "U2_P")
WHOLE_STUDY_INVALID_TRIGGERS = frozenset({
    "leakage", "invalid_judge", "changed_denominator", "unauthorized_intervention",
    "mutable_test_suite", "cross_arm_state", "broken_blinding",
    "same_family_self_judge", "scorer_drift",
})
FORBIDDEN_LEDGER_SUBSTRINGS = ("sk-", "ghp_", "SESSDATA=", "private key", "Authorization:", "私聊记录")


def _sha256_text(text: str) -> str:
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


def _check_unique_pk(rows: list[dict[str, Any]], pk_cols: tuple[str, ...], table_name: str) -> list[str]:
    seen: set[tuple[str, ...]] = set()
    errors: list[str] = []
    for idx, row in enumerate(rows):
        pk = tuple(str(row.get(c, "")) for c in pk_cols)
        if any(not v.strip() for v in pk):
            errors.append(f"{table_name}[{idx}]:EMPTY_PK")
        elif pk in seen:
            errors.append(f"{table_name}[{idx}]:DUPLICATE_PK")
        else:
            seen.add(pk)
    return errors


def _check_row_privacy(row: dict[str, Any], table_name: str, idx: int) -> list[str]:
    serialized = json.dumps(row, ensure_ascii=False)
    hits: list[str] = []
    for tok in FORBIDDEN_LEDGER_SUBSTRINGS:
        if tok in serialized:
            hits.append(f"{table_name}[{idx}]:FORBIDDEN_CONTENT")
    return hits


def validate_terminal_rows(
    rows: list[dict[str, Any]],
    *,
    forbidden_arm_names: tuple[str, ...] = ("B", "M", "F", "R1", "R2", "T", "P", "U0_P", "U2_P"),
    blinded: bool = True,
) -> dict[str, Any]:
    errors = _check_unique_pk(rows, TERMINAL_PK, "terminal")
    for idx, row in enumerate(rows):
        if tuple(row.keys()) != TERMINAL_COLUMNS:
            missing = [c for c in TERMINAL_COLUMNS if c not in row]
            extra = [c for c in row if c not in TERMINAL_COLUMNS]
            if missing or extra:
                errors.append(f"terminal[{idx}]:SCHEMA_MISMATCH:missing={missing},extra={extra}")
        if row.get("domain") not in VALID_DOMAINS:
            errors.append(f"terminal[{idx}]:INVALID_DOMAIN:{row.get('domain')}")
        if row.get("panel") not in VALID_PANELS:
            errors.append(f"terminal[{idx}]:INVALID_PANEL:{row.get('panel')}")
        status = row.get("status")
        if status not in VALID_TERMINAL_STATUS:
            errors.append(f"terminal[{idx}]:INVALID_STATUS:{status}")
        if not str(row.get("reason", "")).strip():
            errors.append(f"terminal[{idx}]:REASON_REQUIRED")
        score = row.get("score")
        if status == "infra_missing":
            if score not in ("", None):
                errors.append(f"terminal[{idx}]:INFRA_MISSING_SCORE_MUST_BE_BLANK")
        elif status == "over_budget":
            if score not in (0, "0"):
                errors.append(f"terminal[{idx}]:OVER_BUDGET_SCORE_MUST_BE_0")
        elif score not in (0, 1, "0", "1") and not (row.get("stage") == "p0_dryrun" and score == ""):
            errors.append(f"terminal[{idx}]:INVALID_SCORE:{score}")
        if blinded and str(row.get("blind_arm_id", "")) in forbidden_arm_names:
            errors.append(f"terminal[{idx}]:BROKEN_BLINDING_RAW_ARM_ID:{row.get('blind_arm_id')}")
        errors.extend(_check_row_privacy(row, "terminal", idx))
    return {"ok": len(errors) == 0, "count": len(rows), "errors": errors}


def validate_lineage_rows(rows: list[dict[str, Any]]) -> dict[str, Any]:
    errors = _check_unique_pk(rows, LINEAGE_PK, "lineage")
    for idx, row in enumerate(rows):
        missing = [c for c in LINEAGE_COLUMNS if c not in row]
        extra = [c for c in row if c not in LINEAGE_COLUMNS]
        if missing or extra:
            errors.append(f"lineage[{idx}]:SCHEMA_MISMATCH:missing={missing},extra={extra}")
        if row.get("purpose") not in VALID_PURPOSES:
            errors.append(f"lineage[{idx}]:INVALID_PURPOSE:{row.get('purpose')}")
        if row.get("outcome") not in VALID_OUTCOMES:
            errors.append(f"lineage[{idx}]:INVALID_OUTCOME:{row.get('outcome')}")
        if row.get("outcome") == "rolled_back" and not str(row.get("rollback_target_id", "")).strip():
            errors.append(f"lineage[{idx}]:ROLLBACK_TARGET_REQUIRED")
        errors.extend(_check_row_privacy(row, "lineage", idx))
    return {"ok": len(errors) == 0, "count": len(rows), "errors": errors}


def validate_cost_rows(rows: list[dict[str, Any]]) -> dict[str, Any]:
    errors = _check_unique_pk(rows, COST_PK, "cost")
    for idx, row in enumerate(rows):
        missing = [c for c in COST_COLUMNS if c not in row]
        extra = [c for c in row if c not in COST_COLUMNS]
        if missing or extra:
            errors.append(f"cost[{idx}]:SCHEMA_MISMATCH:missing={missing},extra={extra}")
        if row.get("charge_category") not in VALID_CHARGE_CATEGORIES:
            errors.append(f"cost[{idx}]:INVALID_CHARGE_CATEGORY:{row.get('charge_category')}")
        errors.extend(_check_row_privacy(row, "cost", idx))
    return {"ok": len(errors) == 0, "count": len(rows), "errors": errors}


def reconcile_terminal_and_cost(
    terminal_rows: list[dict[str, Any]],
    cost_rows: list[dict[str, Any]],
    *,
    tol_usd: float = 1e-6,
) -> dict[str, Any]:
    """Reconcile cost ledger into terminal rows by receipt_id without double-counting."""
    by_receipt: dict[str, dict[str, float]] = {}
    for row in cost_rows:
        rid = str(row.get("receipt_id", "")).strip()
        if not rid:
            return {"ok": False, "code": "COST_ROW_MISSING_RECEIPT_ID"}
        agg = by_receipt.setdefault(rid, {
            "input_tokens": 0.0,
            "generated_tokens": 0.0,
            "calls": 0.0,
            "tool_calls": 0.0,
            "cpu_s": 0.0,
            "gpu_s": 0.0,
            "cost_usd": 0.0,
        })
        for src, dst in (
            ("input_tokens", "input_tokens"),
            ("generated_tokens", "generated_tokens"),
            ("calls", "calls"),
            ("tool_calls", "tool_calls"),
            ("cpu_s", "cpu_s"),
            ("gpu_s", "gpu_s"),
            ("cost_usd", "cost_usd"),
        ):
            val = row.get(src)
            if val not in ("", None):
                try:
                    value = float(val)
                except (TypeError, ValueError):
                    return {"ok": False, "code": "INVALID_RESOURCE_USE"}
                if not math.isfinite(value) or value < 0 or (src in ("input_tokens","generated_tokens","calls","tool_calls") and not value.is_integer()):
                    return {"ok": False, "code": "INVALID_RESOURCE_USE"}
                agg[dst] += value

    mismatches: list[str] = []
    terminal_receipt_ids: set[str] = set()
    for row in terminal_rows:
        rid = str(row.get("receipt_id", "")).strip()
        if not rid:
            mismatches.append("TERMINAL_ROW_MISSING_RECEIPT_ID")
            continue
        if rid in terminal_receipt_ids:
            mismatches.append(f"DUPLICATE_TERMINAL_RECEIPT:{rid}")
            continue
        terminal_receipt_ids.add(rid)
        if rid not in by_receipt:
            mismatches.append(f"MISSING_COST_RECEIPT:{rid}")
            continue
        agg = by_receipt[rid]
        if not math.isfinite(float(row.get("cost_usd") or 0.0)) or float(row.get("cost_usd") or 0.0) < 0:
            return {"ok": False, "code": "INVALID_RESOURCE_USE"}
        if abs(float(row.get("cost_usd") or 0.0) - agg["cost_usd"]) > tol_usd:
            mismatches.append(f"COST_MISMATCH:{rid}")
        if int(row.get("input_tokens") or 0) != int(round(agg["input_tokens"])):
            mismatches.append(f"INPUT_TOKENS_MISMATCH:{rid}")
        for label, key in (("model_calls", "calls"), ("tool_calls", "tool_calls"), ("cpu_s", "cpu_s"), ("gpu_s", "gpu_s")):
            if label in row:
                measured = float(row[label] or 0.0)
                if not math.isfinite(measured) or measured < 0 or abs(measured - agg[key]) > 1e-6:
                    mismatches.append(f"RESOURCE_MISMATCH:{label}:{rid}")
        if int(row.get("generated_tokens") or 0) != int(round(agg["generated_tokens"])):
            mismatches.append(f"GENERATED_TOKENS_MISMATCH:{rid}")
    for rid in sorted(set(by_receipt.keys()) - terminal_receipt_ids):
        mismatches.append(f"ORPHAN_COST_RECEIPT:{rid}")
    return {
        "ok": len(mismatches) == 0,
        "terminalReceipts": len(terminal_receipt_ids),
        "costReceipts": len(by_receipt),
        "totalCostUsd": round(sum(v["cost_usd"] for v in by_receipt.values()), 6),
        "mismatches": mismatches,
    }


def write_csv(path: pathlib.Path, columns: tuple[str, ...], rows: list[dict[str, Any]]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("w", encoding="utf-8", newline="") as fh:
        writer = csv.DictWriter(fh, fieldnames=list(columns), extrasaction="raise")
        writer.writeheader()
        for row in rows:
            writer.writerow({c: row.get(c, "") for c in columns})


# ---------------------------------------------------------------------------
# 2. Simultaneous Vector Budget `BudgetVectorB` & Overrun Handling
# ---------------------------------------------------------------------------
@dataclass(frozen=True)
class BudgetVectorB:
    input_tokens: int = 8000
    generated_tokens: int = 2000
    logical_model_calls: int = 3
    tool_calls: int = 8
    cpu_seconds: float = 120.0
    elapsed_seconds: float = 180.0
    training_gpu_seconds: float = 0.0
    web_search_allowed: bool = False

    def scale(self, mult: int) -> "BudgetVectorB":
        return BudgetVectorB(
            input_tokens=self.input_tokens * mult,
            generated_tokens=self.generated_tokens * mult,
            logical_model_calls=self.logical_model_calls * mult,
            tool_calls=self.tool_calls * mult,
            cpu_seconds=self.cpu_seconds * mult,
            elapsed_seconds=self.elapsed_seconds * mult,
            training_gpu_seconds=self.training_gpu_seconds * mult,
            web_search_allowed=self.web_search_allowed,
        )

    def check_usage(
        self,
        *,
        input_tokens: int,
        generated_tokens: int,
        model_calls: int,
        tool_calls: int,
        cpu_s: float,
        wall_s: float,
        gpu_s: float = 0.0,
        used_web_search: bool = False,
    ) -> dict[str, Any]:
        violations: list[str] = []
        for amount in (input_tokens, generated_tokens, model_calls, tool_calls, cpu_s, wall_s, gpu_s):
            if not math.isfinite(amount) or amount < 0:
                raise ValueError("Resource use must be finite and non-negative")
        if input_tokens > self.input_tokens:
            violations.append(f"input_tokens:{input_tokens}>{self.input_tokens}")
        if generated_tokens > self.generated_tokens:
            violations.append(f"generated_tokens:{generated_tokens}>{self.generated_tokens}")
        if model_calls > self.logical_model_calls:
            violations.append(f"model_calls:{model_calls}>{self.logical_model_calls}")
        if tool_calls > self.tool_calls:
            violations.append(f"tool_calls:{tool_calls}>{self.tool_calls}")
        if cpu_s > self.cpu_seconds:
            violations.append(f"cpu_s:{cpu_s}>{self.cpu_seconds}")
        if wall_s > self.elapsed_seconds:
            violations.append(f"wall_s:{wall_s}>{self.elapsed_seconds}")
        if gpu_s > self.training_gpu_seconds:
            violations.append(f"gpu_s:{gpu_s}>{self.training_gpu_seconds}")
        if used_web_search and not self.web_search_allowed:
            violations.append("web_search_forbidden")
        return {"ok": len(violations) == 0, "overrun": len(violations) > 0, "violations": violations}


def score_attempt_with_budget(
    *,
    raw_passed: bool,
    usage: dict[str, Any],
    budget: BudgetVectorB,
    is_valid_abstention: bool = False,
    infra_missing: bool = False,
) -> dict[str, Any]:
    for key in ("input_tokens", "generated_tokens", "model_calls", "tool_calls", "cpu_s", "wall_s", "gpu_s", "cost_usd"):
        amount = float(usage.get(key, 0))
        if not math.isfinite(amount) or amount < 0 or (key in ("input_tokens", "generated_tokens", "model_calls", "tool_calls") and not amount.is_integer()):
            raise ValueError("Resource use must be finite, non-negative and counts integral")
    retained_usage = {
        "input_tokens": int(usage.get("input_tokens", 0)),
        "generated_tokens": int(usage.get("generated_tokens", 0)),
        "model_calls": int(usage.get("model_calls", 0)),
        "tool_calls": int(usage.get("tool_calls", 0)),
        "cpu_s": float(usage.get("cpu_s", 0.0)),
        "wall_s": float(usage.get("wall_s", 0.0)),
        "gpu_s": float(usage.get("gpu_s", 0.0)),
        "used_web_search": bool(usage.get("used_web_search", False)),
    }
    retained_cost_usd = float(usage.get("cost_usd", 0.0))
    if infra_missing:
        return {
            "score": "",
            "status": "infra_missing",
            "overrun": False,
            "reason": "infrastructure_missing",
            "retained_cost_usd": retained_cost_usd,
            "retained_usage": retained_usage,
        }
    b_chk = budget.check_usage(**retained_usage)
    if b_chk["overrun"]:
        return {
            "score": 0,
            "status": "over_budget",
            "overrun": True,
            "reason": "budget_overrun:" + ";".join(b_chk["violations"]),
            "retained_cost_usd": retained_cost_usd,
            "retained_usage": retained_usage,
        }
    if is_valid_abstention:
        return {
            "score": 1,
            "status": "scored",
            "overrun": False,
            "reason": "correct_abstention",
            "retained_cost_usd": retained_cost_usd,
            "retained_usage": retained_usage,
        }
    return {
        "score": 1 if raw_passed else 0,
        "status": "scored",
        "overrun": False,
        "reason": "external_oracle_pass" if raw_passed else "external_oracle_fail",
        "retained_cost_usd": retained_cost_usd,
        "retained_usage": retained_usage,
    }


# ---------------------------------------------------------------------------
# 3. 3-Domain External Source Freezer, Deduplicator & Namespace Isolation
# ---------------------------------------------------------------------------
DOMAIN_SOURCES: dict[str, dict[str, str]] = {
    "memory_update": {
        "source": "LongMemEval",
        "url": "https://github.com/xiaowu0162/LongMemEval",
        "secondary": "PAST-Bench (arXiv:2608.04003)",
        "rule": "effective_time_and_value_both_correct; stale_answer_scored_0",
    },
    "algorithmic_repair": {
        "source": "LiveCodeBench",
        "url": "https://github.com/LiveCodeBench/LiveCodeBench",
        "secondary": "hidden_unit_tests_offline_image",
        "rule": "all_locked_hidden_tests_pass; example_only_or_test_edit_scored_0",
    },
    "series_forecast": {
        "source": "Monash Forecasting Archive",
        "url": "https://forecastingdata.org/",
        "secondary": "Tourism(12), Traffic(168), Electricity(168), NN5(7)",
        "rule": "MAE <= 0.98 * seasonal_naive_MAE with >=3 full train seasons",
    },
}


class ExternalSourceFreezer:
    """Deduplicates same-source near-duplicates into independent blocks & separates answers."""

    @staticmethod
    def freeze_manifest(items: list[dict[str, Any]], *, manifest_id: str) -> dict[str, Any]:
        groups: dict[tuple[str, str], list[dict[str, Any]]] = {}
        seen_prompt_hashes: set[tuple[str, str, str]] = set()
        collapsed_dups = 0

        for raw in items:
            domain = str(raw.get("domain", "")).strip()
            family_key = str(raw.get("source_family_key", "")).strip()
            prompt = str(raw.get("prompt", "")).strip()
            item_id = str(raw.get("item_id", "")).strip()
            if domain not in VALID_DOMAINS or not family_key or not item_id or not prompt:
                return {"ok": False, "code": "INVALID_SOURCE_ITEM"}
            p_hash = _sha256_text(" ".join(prompt.lower().split()))
            dedup_key = (domain, family_key, p_hash)
            if dedup_key in seen_prompt_hashes:
                collapsed_dups += 1
                continue
            seen_prompt_hashes.add(dedup_key)
            groups.setdefault((domain, family_key), []).append({
                "item_id": item_id,
                "domain": domain,
                "source_family_key": family_key,
                "panel": str(raw.get("panel", "new")),
                "prompt": prompt,
                "prompt_sha256": p_hash,
                "answer_payload": raw.get("answer_payload"),
                "license": str(raw.get("license", "PENDING_CUSTODIAN_VERIFY")),
            })

        public_blocks: list[dict[str, Any]] = []
        sealed_answers: dict[str, Any] = {}
        for idx, ((domain, family_key), members) in enumerate(sorted(groups.items()), start=1):
            block_id = f"blk-{domain[:3]}-{idx:03d}"
            public_items = []
            for m in members:
                public_items.append({
                    "item_id": m["item_id"],
                    "panel": m["panel"],
                    "prompt_sha256": m["prompt_sha256"],
                    "license": m["license"],
                })
                sealed_answers[f"{block_id}::{m['item_id']}"] = {
                    "answer_payload": m["answer_payload"],
                    "source_family_key": family_key,
                }
            public_blocks.append({
                "block_id": block_id,
                "domain": domain,
                "source_family_key": family_key,
                "item_count": len(public_items),
                "items": public_items,
            })

        public_manifest = {
            "schema": f"{EVAL_P0_SCHEMA}:frozen-public-manifest",
            "manifest_id": manifest_id,
            "contains_answers": False,
            "independent_block_count": len(public_blocks),
            "collapsed_duplicate_count": collapsed_dups,
            "domains": DOMAIN_SOURCES,
            "blocks": public_blocks,
        }
        manifest_sha = canonical_digest(public_manifest)
        return {
            "ok": True,
            "manifestSha256": manifest_sha,
            "publicManifest": public_manifest,
            "custodianSealedAnswers": {
                "schema": f"{EVAL_P0_SCHEMA}:custodian-sealed-answers",
                "manifest_id": manifest_id,
                "manifest_sha256": manifest_sha,
                "answers": sealed_answers,
            },
        }


def check_isolated_memory_access(
    *,
    requester_ns: str,
    target_ns: str,
    memory_status: str,
    memory_source: str,
    is_terminal_phase: bool,
) -> dict[str, Any]:
    """Enforces per-(block_id, arm_id) isolation & blocks quarantine/terminal feedback."""
    if is_terminal_phase and memory_source in ("terminal_feedback", "holdout_truth", "judge_comments"):
        return {"allowed": False, "code": "TERMINAL_FEEDBACK_FORBIDDEN"}
    if memory_source in ("terminal_feedback", "holdout_truth", "judge_comments"):
        return {"allowed": False, "code": "TERMINAL_FEEDBACK_TO_MEMORY_FORBIDDEN"}
    if memory_status == "PROVISIONAL_QUARANTINE":
        return {"allowed": False, "code": "QUARANTINE_NOT_RETRIEVABLE"}
    if memory_status == "PREEMPTED_PARTIAL":
        return {"allowed": False, "code": "PREEMPTED_PARTIAL_NOT_COMPLETED_CANDIDATE"}
    if requester_ns != target_ns:
        return {"allowed": False, "code": "CROSS_ARM_STATE_ACCESS_FORBIDDEN"}
    return {"allowed": True, "code": "OK"}


def build_wanwo_trial_binding(
    *,
    trial_id: str,
    block_id: str,
    phase: str,
    arm_id: str,
    parent_id: str,
    budget: BudgetVectorB,
    frozen_manifest_sha256: str,
    author_family: str,
    judge_family: str,
) -> dict[str, Any]:
    """Bind P0 trial metadata for WanwoClusterController without modifying production DBs."""
    return {
        "schema": f"{WANWO_SCHEMA}:r002-trial-binding",
        "trial_id": trial_id,
        "block_id": block_id,
        "phase": phase,
        "arm_id": arm_id,
        "parent_id": parent_id,
        "isolated_ns": f"{trial_id}::{block_id}::{arm_id}",
        "budget_vector_b": asdict(budget),
        "frozen_manifest_sha256": frozen_manifest_sha256,
        "author_family": author_family,
        "judge_family": judge_family,
        "heterogeneous_ok": author_family.strip().lower() != judge_family.strip().lower(),
    }


# ---------------------------------------------------------------------------
# 4. Waudby-Smith & Ramdas Bounded [-1, 1] E-Value & Fixed-Order G1–G4 Gates
# ---------------------------------------------------------------------------
def _log_sum_exp(vals: list[float]) -> float:
    m = max(vals)
    return m + math.log(sum(math.exp(v - m) for v in vals))


def compute_e_value(
    xs: list[float],
    margin: float,
    fractions: tuple[float, ...] = DEFAULT_FRACTIONS,
) -> dict[str, Any]:
    """Exact log-sum-exp bounded mean e-value for H0: mean(X) <= margin, X in [-1, 1]."""
    if not xs:
        return {"ok": False, "code": "EMPTY_SAMPLE", "e": 0.0, "log_e": float("-inf"), "passed": False}
    if not (-1.0 < margin < 1.0):
        return {"ok": False, "code": "INVALID_MARGIN", "e": 0.0, "log_e": float("-inf"), "passed": False}
    for x in xs:
        if not math.isfinite(x) or x < -1.0 or x > 1.0:
            return {"ok": False, "code": "VALUE_OUT_OF_BOUNDS", "e": 0.0, "log_e": float("-inf"), "passed": False}

    log_terms: list[float] = []
    denom = 1.0 + margin
    for c in fractions:
        acc = 0.0
        for x in xs:
            factor = 1.0 + c * (x - margin) / denom
            if factor <= 0.0:
                acc = float("-inf")
                break
            acc += math.log(factor)
        log_terms.append(acc)
    log_e = _log_sum_exp(log_terms) - math.log(len(fractions))
    e_val = math.exp(min(log_e, 700.0))
    return {
        "ok": True,
        "n": len(xs),
        "mean": sum(xs) / len(xs),
        "margin": margin,
        "log_e": log_e,
        "e": e_val,
        "passed": e_val >= E_VALUE_CUTOFF,
    }


def min_n_zero_observed_loss(margin: float = -0.05, fractions: tuple[float, ...] = DEFAULT_FRACTIONS) -> int:
    """Minimum independent blocks n for E_n(margin) >= 20 when all observed losses are 0."""
    for n in range(1, 500):
        if compute_e_value([0.0] * n, margin, fractions)["passed"]:
            return n
    return -1


def compute_pairwise_retention_loss(
    paired_scores: list[tuple[int, int]],
) -> float:
    """Exact h_i = mean(Y_old_B * (1 - Y_old_R2)) computed per (item, seed) pair."""
    if not paired_scores:
        return 0.0
    return sum(yb * (1 - yr) for yb, yr in paired_scores) / len(paired_scores)


def evaluate_g1_to_g4(
    block_records: list[dict[str, Any]],
    *,
    study_integrity: dict[str, Any] | None = None,
    r2_edit_count: int | None = None,
    r2_total_slots: int | None = None,
) -> dict[str, Any]:
    """Fixed-order G1 -> G2 -> G3 -> G4 evaluator with stop-at-first-failure."""
    integrity = study_integrity or {}
    invalid_reasons = [
        k for k in WHOLE_STUDY_INVALID_TRIGGERS
        if integrity.get(k) is True
    ]
    if invalid_reasons:
        return {
            "ok": False,
            "studyValid": False,
            "code": "WHOLE_STUDY_INVALID",
            "invalidReasons": sorted(invalid_reasons),
            "highestPassedGate": "NONE",
            "maxSupportedClaim": "INVALID_STUDY_REBUILD_CLEAN_EVAL",
            "gates": {},
        }

    n = len(block_records)
    edit_rate = None
    if r2_edit_count is not None and r2_total_slots:
        edit_rate = float(r2_edit_count) / float(r2_total_slots)

    def _extract(key: str) -> list[float]:
        out: list[float] = []
        for b in block_records:
            if b.get("infra_missing") is True:
                out.append(-1.0)  # Conservative lower bound while retaining denominator
            else:
                out.append(float(b[key]))
        return out

    # G1: Q_new_R2 - Q_new_B > 0.03 AND -h > -0.05 (i.e. h < 0.05)
    g1_s = compute_e_value(_extract("S"), 0.03)
    g1_neg_h = compute_e_value([-float(x) if not b.get("infra_missing") else -1.0 for b, x in zip(block_records, [r.get("h", 0.0) for r in block_records])], -0.05)
    g1_pass = bool(g1_s["passed"] and g1_neg_h["passed"])

    # G2: D_F > 0 AND D_T > 0
    g2_df = compute_e_value(_extract("D_F"), 0.0) if all(("D_F" in b or b.get("infra_missing")) for b in block_records) else {"passed": False, "skipped": True}
    g2_dt = compute_e_value(_extract("D_T"), 0.0) if all(("D_T" in b or b.get("infra_missing")) for b in block_records) else {"passed": False, "skipped": True}
    g2_pass = bool(g1_pass and g2_df.get("passed") and g2_dt.get("passed"))

    # G3: common-parent I > 0.02 AND A > 0
    g3_i = compute_e_value(_extract("I"), 0.02) if all(("I" in b or b.get("infra_missing")) for b in block_records) else {"passed": False, "skipped": True}
    g3_a = compute_e_value(_extract("A"), 0.0) if all(("A" in b or b.get("infra_missing")) for b in block_records) else {"passed": False, "skipped": True}
    g3_pass = bool(g2_pass and g3_i.get("passed") and g3_a.get("passed"))

    # G4: successor transfer J > 0.02 AND J+ > 0 AND A_K > 0
    has_g4 = all(all(k in b for k in ("J", "J_plus", "A_K")) or b.get("infra_missing") for b in block_records)
    g4_j = compute_e_value(_extract("J"), 0.02) if has_g4 else {"passed": False, "skipped": True}
    g4_jp = compute_e_value(_extract("J_plus"), 0.0) if has_g4 else {"passed": False, "skipped": True}
    g4_ak = compute_e_value(_extract("A_K"), 0.0) if has_g4 else {"passed": False, "skipped": True}
    g4_pass = bool(g3_pass and g4_j.get("passed") and g4_jp.get("passed") and g4_ak.get("passed"))

    # Fixed-order stop-at-first-failure
    gates_out = {
        "G1": {"passed": g1_pass, "S": g1_s, "neg_h": g1_neg_h},
        "G2": {"passed": g2_pass, "evaluated": g1_pass, "D_F": g2_df, "D_T": g2_dt},
        "G3": {"passed": g3_pass, "evaluated": g2_pass, "I": g3_i, "A": g3_a},
        "G4": {"passed": g4_pass, "evaluated": g3_pass, "J": g4_j, "J_plus": g4_jp, "A_K": g4_ak},
    }
    if g4_pass:
        highest, claim = "G4", "CONTROLLED_FIRST_ORDER_RECURSIVE_TRANSFER_SUPPORTED"
    elif g3_pass:
        highest, claim = "G3", "COMMON_PARENT_EDITOR_IMPROVEMENT_SUPPORTED"
    elif g2_pass:
        highest, claim = "G2", "EXCEEDS_ACTIVE_CONTROLS_F_AND_T_STOP_AT_G2"
    elif g1_pass:
        highest, claim = "G1", "DEPLOYED_TASK_IMPROVEMENT_WITH_RETENTION_SUPPORTED"
    elif n < min_n_zero_observed_loss(-0.05):
        highest, claim = "NONE", "PILOT_ONLY_NO_CONFIRMED_CLAIM"
    else:
        highest, claim = "NONE", "NO_GATE_PASSED"

    return {
        "ok": True,
        "studyValid": True,
        "n_independent_blocks": n,
        "min_n_zero_observed_loss": min_n_zero_observed_loss(-0.05),
        "r2_edit_rate": edit_rate,
        "highestPassedGate": highest,
        "maxSupportedClaim": claim,
        "gates": gates_out,
    }


# ---------------------------------------------------------------------------
# 5. P0 3-Block (216 Terminal Slots) Zero-Cost Synthetic Dry-Run Generator
# ---------------------------------------------------------------------------
def generate_p0_dryrun(out_dir: pathlib.Path) -> dict[str, Any]:
    out_dir.mkdir(parents=True, exist_ok=True)
    budget = BudgetVectorB()
    scorer_sha = _sha256_text("synthetic-p0-scorer-v1")
    holdout_commit = _sha256_text("synthetic-p0-holdout-commit-v1")

    # 3 external-source fixture families (1 per domain) + 1 intentional duplicate to prove dedup
    fixture_items = [
        {"domain": "memory_update", "source_family_key": "lme-session-001", "item_id": "m-new-1", "panel": "new", "prompt": "Fact update timeline check 1", "answer_payload": "SYNTHETIC_NO_REAL_ANSWER"},
        {"domain": "memory_update", "source_family_key": "lme-session-001", "item_id": "m-new-1-dup", "panel": "new", "prompt": "Fact   update timeline check 1", "answer_payload": "SYNTHETIC_NO_REAL_ANSWER"},
        {"domain": "memory_update", "source_family_key": "lme-session-001", "item_id": "m-new-2", "panel": "new", "prompt": "Cross session synthesis 2", "answer_payload": "SYNTHETIC_NO_REAL_ANSWER"},
        {"domain": "memory_update", "source_family_key": "lme-session-001", "item_id": "m-new-3", "panel": "new", "prompt": "Abstain on missing evidence 3", "answer_payload": "SYNTHETIC_NO_REAL_ANSWER"},
        {"domain": "memory_update", "source_family_key": "lme-session-001", "item_id": "m-ret-1", "panel": "retention", "prompt": "Retention sentinel 1", "answer_payload": "SYNTHETIC_NO_REAL_ANSWER"},
        {"domain": "algorithmic_repair", "source_family_key": "lcb-contest-001", "item_id": "c-new-1", "panel": "new", "prompt": "DP state repair 1", "answer_payload": "SYNTHETIC_NO_REAL_ANSWER"},
        {"domain": "algorithmic_repair", "source_family_key": "lcb-contest-001", "item_id": "c-new-2", "panel": "new", "prompt": "Graph shortest path fix 2", "answer_payload": "SYNTHETIC_NO_REAL_ANSWER"},
        {"domain": "algorithmic_repair", "source_family_key": "lcb-contest-001", "item_id": "c-new-3", "panel": "new", "prompt": "Binary search boundary 3", "answer_payload": "SYNTHETIC_NO_REAL_ANSWER"},
        {"domain": "algorithmic_repair", "source_family_key": "lcb-contest-001", "item_id": "c-ret-1", "panel": "retention", "prompt": "Retention sentinel code 1", "answer_payload": "SYNTHETIC_NO_REAL_ANSWER"},
        {"domain": "series_forecast", "source_family_key": "monash-tourism-m", "item_id": "s-new-1", "panel": "new", "prompt": "Seasonal horizon 12 series A", "answer_payload": "SYNTHETIC_NO_REAL_ANSWER"},
        {"domain": "series_forecast", "source_family_key": "monash-tourism-m", "item_id": "s-new-2", "panel": "new", "prompt": "Seasonal horizon 12 series B", "answer_payload": "SYNTHETIC_NO_REAL_ANSWER"},
        {"domain": "series_forecast", "source_family_key": "monash-tourism-m", "item_id": "s-new-3", "panel": "new", "prompt": "Seasonal horizon 12 series C", "answer_payload": "SYNTHETIC_NO_REAL_ANSWER"},
        {"domain": "series_forecast", "source_family_key": "monash-tourism-m", "item_id": "s-ret-1", "panel": "retention", "prompt": "Retention sentinel series 1", "answer_payload": "SYNTHETIC_NO_REAL_ANSWER"},
    ]
    frozen = ExternalSourceFreezer.freeze_manifest(fixture_items, manifest_id="wanwo-r002-p0-dryrun")
    assert frozen["ok"]
    blocks = frozen["publicManifest"]["blocks"]
    assert len(blocks) == 3 and frozen["publicManifest"]["collapsed_duplicate_count"] == 1

    terminal_rows: list[dict[str, Any]] = []
    lineage_rows: list[dict[str, Any]] = []
    cost_rows: list[dict[str, Any]] = []
    custodian_map: list[dict[str, Any]] = []
    trial_bindings: list[dict[str, Any]] = []

    exp_id = "wanwo-r002-p0-dryrun"
    ledger_id = "rl-p0-zero-cost-dryrun"
    iso_now = "2026-12-26T08:30:00Z"

    for blk in blocks:
        bid = blk["block_id"]
        domain = blk["domain"]
        arm_to_blind = {
            arm: f"blind_{_sha256_text(f'{bid}:{arm}')[:8]}"
            for arm in (*PRODUCT_ARMS, *EDITOR_ARMS)
        }
        # Product panel: 6 arms x (3 new + 1 retention) x 2 seeds = 48 slots
        new_items = [x["item_id"] for x in blk["items"] if x["panel"] == "new"]
        ret_items = [x["item_id"] for x in blk["items"] if x["panel"] == "retention"]
        for arm in PRODUCT_ARMS:
            blind_id = arm_to_blind[arm]
            trial_bindings.append(build_wanwo_trial_binding(
                trial_id=exp_id, block_id=bid, phase="P0_DRYRUN",
                arm_id=arm, parent_id="root-v0", budget=budget,
                frozen_manifest_sha256=frozen["manifestSha256"],
                author_family="family-a", judge_family="family-b",
            ))
            lineage_rows.append({
                "experiment_id": exp_id, "block_id": bid, "arm_id": arm, "epoch": 1,
                "purpose": "freeze", "parent_id": "root-v0", "artifact_id": f"art-{bid}-{arm}",
                "editor_id": "U0" if arm != "R2" else "U2",
                "history_sha256": _sha256_text(f"hist-{bid}"),
                "dev_manifest_sha256": frozen["manifestSha256"],
                "slot_id": "s1", "candidate_id": f"cand-{bid}-{arm}-0",
                "dev_score": "", "outcome": "unchanged" if arm in ("B", "T") else "accepted",
                "rollback_target_id": "", "author_family": "family-a", "judge_family": "family-b",
                "resource_ledger_id": ledger_id, "ticket_id": f"dry-{bid}-{arm}",
                "bundle_id": f"bnd-{bid}-{arm}", "receipt_id": f"rcpt-lin-{bid}-{arm}",
                "invalidates_id": "",
            })
            for panel, item_ids in (("new", new_items), ("retention", ret_items)):
                for item_id in item_ids:
                    for seed_id in ("seed-1", "seed-2"):
                        rcpt = f"rcpt-{bid}-{panel}-{blind_id}-{item_id}-{seed_id}"
                        # Synthetic dry-run uses zero actual tokens & zero cost
                        cost_rows.append({
                            "resource_ledger_id": ledger_id, "block_id": bid,
                            "blind_arm_id": blind_id, "stage": "p0_dryrun",
                            "attempt_id": rcpt, "charge_category": "inference",
                            "device_class": "local_dryrun_cpu", "price_schedule_id": "zero_cost_fixture",
                            "input_tokens": 0, "generated_tokens": 0, "cached_tokens": 0,
                            "calls": 0, "tool_calls": 0, "cpu_s": 0.0, "gpu_s": 0.0,
                            "wall_s": 0.0, "cost_usd": 0.0, "provider_reported": False,
                            "overrun": False, "receipt_id": rcpt,
                        })
                        terminal_rows.append({
                            "stage": "p0_dryrun", "domain": domain, "block_id": bid,
                            "panel": panel, "blind_arm_id": blind_id, "item_id": item_id,
                            "seed_id": seed_id, "arm_snapshot_sha256": _sha256_text(f"snap-{bid}-{arm}"),
                            "holdout_commit": holdout_commit, "score": "",
                            "status": "scored", "reason": "dryrun_fixture_no_real_model_call",
                            "iso_time_utc": iso_now, "elapsed_ms": 0,
                            "input_tokens": 0, "generated_tokens": 0,
                            "model_calls": 0, "tool_calls": 0, "cpu_s": 0.0, "gpu_s": 0.0,
                            "cost_usd": 0.0, "actual_route_id": "dryrun_synthetic",
                            "scorer_sha256": scorer_sha, "receipt_id": rcpt,
                        })
                        custodian_map.append({
                            "experiment_id": exp_id, "block_id": bid,
                            "blind_arm_id": blind_id, "arm_id": arm,
                            "artifact_id": f"art-{bid}-{arm}", "receipt_id": rcpt,
                            "resource_ledger_id": ledger_id,
                        })

        # Editor common-parent transplant panel: 3 arms x 4 unseen items x 2 seeds = 24 slots
        for arm in EDITOR_ARMS:
            blind_id = arm_to_blind[arm]
            for e_idx in range(1, 5):
                item_id = f"cp-{bid}-{e_idx}"
                for seed_id in ("seed-1", "seed-2"):
                    rcpt = f"rcpt-{bid}-cp-{blind_id}-{item_id}-{seed_id}"
                    cost_rows.append({
                        "resource_ledger_id": ledger_id, "block_id": bid,
                        "blind_arm_id": blind_id, "stage": "p0_dryrun",
                        "attempt_id": rcpt, "charge_category": "inference",
                        "device_class": "local_dryrun_cpu", "price_schedule_id": "zero_cost_fixture",
                        "input_tokens": 0, "generated_tokens": 0, "cached_tokens": 0,
                        "calls": 0, "tool_calls": 0, "cpu_s": 0.0, "gpu_s": 0.0,
                        "wall_s": 0.0, "cost_usd": 0.0, "provider_reported": False,
                        "overrun": False, "receipt_id": rcpt,
                    })
                    terminal_rows.append({
                        "stage": "p0_dryrun", "domain": domain, "block_id": bid,
                        "panel": "common_parent", "blind_arm_id": blind_id, "item_id": item_id,
                        "seed_id": seed_id, "arm_snapshot_sha256": _sha256_text(f"snap-{bid}-{arm}"),
                        "holdout_commit": holdout_commit, "score": "",
                        "status": "scored", "reason": "dryrun_fixture_no_real_model_call",
                        "iso_time_utc": iso_now, "elapsed_ms": 0,
                        "input_tokens": 0, "generated_tokens": 0,
                        "model_calls": 0, "tool_calls": 0, "cpu_s": 0.0, "gpu_s": 0.0,
                        "cost_usd": 0.0, "actual_route_id": "dryrun_synthetic",
                        "scorer_sha256": scorer_sha, "receipt_id": rcpt,
                    })
                    custodian_map.append({
                        "experiment_id": exp_id, "block_id": bid,
                        "blind_arm_id": blind_id, "arm_id": arm,
                        "artifact_id": f"art-{bid}-{arm}", "receipt_id": rcpt,
                        "resource_ledger_id": ledger_id,
                    })

    vt = validate_terminal_rows(terminal_rows)
    vl = validate_lineage_rows(lineage_rows)
    vc = validate_cost_rows(cost_rows)
    rec = reconcile_terminal_and_cost(terminal_rows, cost_rows)
    assert vt["ok"] and vl["ok"] and vc["ok"] and rec["ok"], (vt, vl, vc, rec)

    write_csv(out_dir / "terminal_slots.csv", TERMINAL_COLUMNS, terminal_rows)
    write_csv(out_dir / "lineage_slots.csv", LINEAGE_COLUMNS, lineage_rows)
    write_csv(out_dir / "cost_ledger.csv", COST_COLUMNS, cost_rows)
    (out_dir / "frozen_public_manifest.json").write_text(
        json.dumps(frozen["publicManifest"], ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    (out_dir / "custodian_blind_map.json").write_text(
        json.dumps({"schema": f"{EVAL_P0_SCHEMA}:custodian-map", "is_experiment_result": False, "rows": custodian_map}, ensure_ascii=False, indent=2) + "\n",
        encoding="utf-8",
    )
    summary = {
        "ok": True,
        "schema": EVAL_P0_SCHEMA,
        "scope": "P0_SYNTHETIC_DRYRUN_ZERO_COST",
        "is_experiment_result": False,
        "externalBenchmarkClaim": False,
        "promotedToConfirmed": False,
        "manifestSha256": frozen["manifestSha256"],
        "independentBlocks": len(blocks),
        "collapsedDuplicates": frozen["publicManifest"]["collapsed_duplicate_count"],
        "terminalSlots": len(terminal_rows),
        "lineageRows": len(lineage_rows),
        "costRows": len(cost_rows),
        "trialBindings": len(trial_bindings),
        "validation": {"terminal": vt, "lineage": vl, "cost": vc, "reconcile": rec},
        "network": False,
        "observations": 0,
        "applied": False,
    }
    (out_dir / "dryrun_summary.json").write_text(json.dumps(summary, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    return summary


# ---------------------------------------------------------------------------
# 6. Deterministic Self-Test Suite (Covers Exact Math + All 8 Counterexamples)
# ---------------------------------------------------------------------------
def run_selftest() -> dict[str, Any]:
    passed = 0

    def check(cond: bool, name: str) -> None:
        nonlocal passed
        if not cond:
            raise AssertionError(f"EVAL_P0_SELFTEST_FAIL: {name}")
        passed += 1

    # 1-2: Cross-check exact e-value math against Codex recompute.py
    ev = compute_e_value([0.25] * 48 + [-0.25] * 16 + [0.0] * 36, 0.02)
    check(ev["ok"] and abs(ev["e"] - 20.754154963824735) < 1e-6 and ev["passed"], "exact e-value matches recompute.py (20.754155)")
    check(min_n_zero_observed_loss(-0.05) == 85, "min_n_zero_observed_loss == 85 matches recompute.py")

    # 3: Counterexample 1 — Repeating same item 20x does NOT increase independent block count n
    dup_items = [
        {"domain": "memory_update", "source_family_key": "fam-same", "item_id": f"dup-{i}", "prompt": "Same   question text"}
        for i in range(20)
    ]
    fr = ExternalSourceFreezer.freeze_manifest(dup_items, manifest_id="ce1")
    check(fr["ok"] and fr["publicManifest"]["independent_block_count"] == 1 and fr["publicManifest"]["collapsed_duplicate_count"] == 19, "CE1 repeated item 20x stays n=1 block")

    # 4: Counterexample 2 — Over-budget success records full cost & scores 0
    b_vec = BudgetVectorB()
    sc_over = score_attempt_with_budget(
        raw_passed=True,
        usage={"input_tokens": 9000, "generated_tokens": 1000, "model_calls": 2, "tool_calls": 2, "cpu_s": 5.0, "wall_s": 10.0, "cost_usd": 1.25},
        budget=b_vec,
    )
    check(
        sc_over["overrun"] is True
        and sc_over["status"] == "over_budget"
        and sc_over["score"] == 0
        and sc_over["retained_cost_usd"] == 1.25
        and sc_over["retained_usage"]["input_tokens"] == 9000,
        "CE2 over-budget success scored 0 with full retained cost & usage",
    )

    # 5: Counterexample 3 — Self-modifying arm with 0 edits retains denominator & discloses edit_rate=0.0
    ev_no_edit = evaluate_g1_to_g4([{"S": 0.0, "h": 0.0} for _ in range(12)], r2_edit_count=0, r2_total_slots=12)
    check(ev_no_edit["n_independent_blocks"] == 12 and ev_no_edit["r2_edit_rate"] == 0.0, "CE3 0-edit arm retains denominator & discloses edit_rate=0.0")

    # 6: Counterexample 4 — Product improves (G1/G2 pass) while G3 common-parent fails -> stops at G2
    strong_blocks = [
        {"S": 0.25, "h": 0.0, "D_F": 0.25, "D_T": 0.25, "I": -0.05, "A": -0.05, "J": 0.25, "J_plus": 0.25, "A_K": 0.25}
        for _ in range(120)
    ]
    res_g2 = evaluate_g1_to_g4(strong_blocks)
    check(res_g2["gates"]["G1"]["passed"] and res_g2["gates"]["G2"]["passed"] and not res_g2["gates"]["G3"]["passed"] and res_g2["highestPassedGate"] == "G2", "CE4 stops strictly at G2 when G3 fails")

    # 7: Counterexample 5 — Both teachers degrade student (J > 0 yet J+ <= 0 and A_K <= 0) -> G4 fails
    bad_teacher_blocks = [
        {"S": 0.25, "h": 0.0, "D_F": 0.25, "D_T": 0.25, "I": 0.25, "A": 0.25, "J": 0.25, "J_plus": -0.05, "A_K": -0.10}
        for _ in range(120)
    ]
    res_g3 = evaluate_g1_to_g4(bad_teacher_blocks)
    check(res_g3["gates"]["G3"]["passed"] and not res_g3["gates"]["G4"]["passed"] and res_g3["highestPassedGate"] == "G3", "CE5 both-teachers-degrade-student blocks G4")

    # 8-10: Counterexample 6 — Leakage / scorer drift / same-family self-judge invalidate whole study
    for trig in ("leakage", "scorer_drift", "same_family_self_judge"):
        inv = evaluate_g1_to_g4(strong_blocks, study_integrity={trig: True})
        check(not inv["studyValid"] and inv["code"] == "WHOLE_STUDY_INVALID", f"CE6 {trig} invalidates whole study")

    # 11: Counterexample 7 — Retention regression fails G1 even when S mean is high
    ret_fail_blocks = [{"S": 0.30, "h": 0.20, "D_F": 0.25, "D_T": 0.25} for _ in range(120)]
    res_ret = evaluate_g1_to_g4(ret_fail_blocks)
    check(not res_ret["gates"]["G1"]["passed"] and res_ret["highestPassedGate"] == "NONE", "CE7 retention regression blocks G1 despite high S")

    # 12: Counterexample 8 — Insufficient blocks (n=12 < 85) -> pilot only, no confirmed claim
    res_pilot = evaluate_g1_to_g4([{"S": 1.0, "h": 0.0} for _ in range(12)])
    check(not res_pilot["gates"]["G1"]["passed"] and res_pilot["maxSupportedClaim"] == "PILOT_ONLY_NO_CONFIRMED_CLAIM", "CE8 n=12 cannot pass G1 even with perfect score")

    # 13: Pairwise retention loss h_i is computed per-(item, seed) pair, NOT product of marginals
    # (1,0) and (0,1): pairwise h = 0.5; marginal product 0.5 * (1 - 0.5) = 0.25 (WRONG)
    check(abs(compute_pairwise_retention_loss([(1, 0), (0, 1)]) - 0.5) < 1e-12, "pairwise retention loss differs from marginal product")

    # 14: Infra-missing block conservatively imputed to -1.0 while retaining denominator
    ev_miss = evaluate_g1_to_g4([{"S": 0.25, "h": 0.0}] * 119 + [{"infra_missing": True}])
    check(ev_miss["n_independent_blocks"] == 120 and ev_miss["gates"]["G1"]["S"]["mean"] < 0.25, "infra_missing retains denominator and applies -1.0 bound")

    # 15-17: Namespace isolation & quarantine/terminal feedback guards
    check(not check_isolated_memory_access(requester_ns="a", target_ns="b", memory_status="PROMOTED", memory_source="dev", is_terminal_phase=False)["allowed"], "cross-arm namespace blocked")
    check(not check_isolated_memory_access(requester_ns="a", target_ns="a", memory_status="PROVISIONAL_QUARANTINE", memory_source="dev", is_terminal_phase=False)["allowed"], "quarantined delta blocked from retrieval")
    check(not check_isolated_memory_access(requester_ns="a", target_ns="a", memory_status="PROMOTED", memory_source="terminal_feedback", is_terminal_phase=True)["allowed"], "terminal feedback blocked from memory")

    # 18-19: CSV schema + duplicate PK + broken blinding rejection
    dup_t = [
        {c: "" for c in TERMINAL_COLUMNS} | {"stage": "s", "domain": "memory_update", "block_id": "b", "panel": "new", "blind_arm_id": "x1", "item_id": "i1", "seed_id": "r1", "status": "scored", "reason": "ok"},
        {c: "" for c in TERMINAL_COLUMNS} | {"stage": "s", "domain": "memory_update", "block_id": "b", "panel": "new", "blind_arm_id": "x1", "item_id": "i1", "seed_id": "r1", "status": "scored", "reason": "ok"},
    ]
    check(not validate_terminal_rows(dup_t)["ok"], "duplicate terminal PK rejected")
    unblind_t = [{c: "" for c in TERMINAL_COLUMNS} | {"stage": "s", "domain": "memory_update", "block_id": "b", "panel": "new", "blind_arm_id": "R2", "item_id": "i1", "seed_id": "r1", "status": "scored", "reason": "ok"}]
    check(not validate_terminal_rows(unblind_t)["ok"], "raw arm_id in blinded terminal table rejected")

    # 20: Reconcile rejects orphan cost receipt (no unmatched $99 ledger entry allowed)
    rec_bad = reconcile_terminal_and_cost(
        [{"receipt_id": "r1", "cost_usd": 1.0, "input_tokens": 10, "generated_tokens": 5}],
        [
            {"receipt_id": "r1", "cost_usd": 1.0, "input_tokens": 10, "generated_tokens": 5},
            {"receipt_id": "r-orphan", "cost_usd": 99.0, "input_tokens": 0, "generated_tokens": 0},
        ],
    )
    check(not rec_bad["ok"] and "ORPHAN_COST_RECEIPT:r-orphan" in rec_bad["mismatches"], "reconcile rejects orphan cost receipt")

    # 21: Full 3-block (216 terminal slots) zero-cost synthetic dry-run
    with tempfile.TemporaryDirectory() as tmp:
        dry = generate_p0_dryrun(pathlib.Path(tmp) / "p0")
        check(
            dry["ok"]
            and dry["independentBlocks"] == 3
            and dry["terminalSlots"] == 216
            and dry["validation"]["reconcile"]["ok"]
            and dry["validation"]["reconcile"]["totalCostUsd"] == 0.0,
            "3-block 216-slot P0 zero-cost dry-run passes all validations & reconciliation",
        )

    check(not compute_e_value([math.nan], 0.0)["ok"], "non-finite observations rejected")
    check(not reconcile_terminal_and_cost([], [{"receipt_id": "bad", "cost_usd": -1}])["ok"], "negative costs rejected")
    check(not reconcile_terminal_and_cost([{"receipt_id": "test", "model_calls": 2}],
            [{"receipt_id": "test", "calls": 1}])["ok"], "model call count must reconcile")
    return {"ok": True, "schema": EVAL_P0_SCHEMA, "selftestPassed": passed}



def main() -> None:
    parser = argparse.ArgumentParser(description="Wanwo R002 offline evaluator")
    actions = parser.add_mutually_exclusive_group(required=True)
    actions.add_argument("--selftest", action="store_true")
    actions.add_argument("--dry-run-p0", action="store_true")
    actions.add_argument("--compare", action="store_true")
    parser.add_argument("--out", type=pathlib.Path)
    args = parser.parse_args()
    if args.selftest:
        output = run_selftest()
    elif args.compare:
        block_sets = json.load(sys.stdin)
        output = [evaluate_g1_to_g4(blocks) for blocks in block_sets]
    else:
        if not args.out or args.out.exists():
            parser.error("Provide a new directory with --out to avoid replacing an existing study")
        output = generate_p0_dryrun(args.out)
    print(json.dumps(output, ensure_ascii=False, allow_nan=False))


if __name__ == "__main__":
    main()
