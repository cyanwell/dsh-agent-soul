#!/usr/bin/env python3
"""
benchmarks/v4/competitors/python_competitors_bridge.py

Same-ruler open-source Python competitor execution bridge for AgentSoul Benchmark v4.0.
Reads a JSON payload from stdin and writes a single JSON response to stdout.
Third-party stdout/warnings are redirected to stderr so the JSON protocol stays spotless.

Implemented arms (100% offline, zero cloud API keys, zero C: drive writes):
  - bm25           : rank_bm25.BM25Plus (mixed CJK-bigram + alphanumeric/symbol tokenizer)
  - dense          : qdrant_client.QdrantClient(":memory:") cosine search on shared vectors
  - hybrid_rrf     : rank_bm25.BM25Plus + qdrant_client dense Reciprocal Rank Fusion (k=60)
  - mem0_local     : authentic mem0ai (mem0.Memory) backed by local Qdrant + SQLite(:memory:)
                     in local_offline_infer_false mode (llmFactExtraction=requires_llm_key)
  - sliding_window : naive recency tail window (no index)
"""

import contextlib
import hashlib
import importlib.metadata
import io
import json
import logging
import math
import os
import re
import sys
import time
import warnings

os.environ["MEM0_TELEMETRY"] = "False"
os.environ["POSTHOG_DISABLED"] = "true"
os.environ["DO_NOT_TRACK"] = "1"
warnings.filterwarnings("ignore")
logging.disable(logging.WARNING)

import numpy as np
from qdrant_client import QdrantClient
from qdrant_client.models import Distance, FieldCondition, Filter, MatchValue, PointStruct, VectorParams
from rank_bm25 import BM25Plus

TOKEN_ALNUM_RE = re.compile(r"[A-Za-z0-9][A-Za-z0-9._:/-]{0,}")
TOKEN_SUBWORD_RE = re.compile(r"[A-Za-z0-9]+")
TOKEN_CJK_RE = re.compile(r"[\u4e00-\u9fff]+")


def tokenize_mixed(text: str) -> list[str]:
    """Mixed Chinese/English/engineering-symbol tokenizer for fair BM25+ evaluation."""
    src = str(text or "")
    tokens: list[str] = []

    for m in TOKEN_ALNUM_RE.findall(src):
        low = m.lower()
        tokens.append(low)
        # Also add split sub-tokens for symbols like ECHO_VECTOR_STALE or v2.6.1
        sub = TOKEN_SUBWORD_RE.findall(low)
        if len(sub) > 1:
            tokens.extend(sub)

    for run in TOKEN_CJK_RE.findall(src):
        if len(run) == 1:
            tokens.append(run)
        else:
            for i in range(len(run) - 1):
                tokens.append(run[i : i + 2])

    return tokens if tokens else ["__empty__"]


def normalize_vec(vec, dim: int) -> list[float]:
    arr = np.asarray(vec, dtype=np.float32)
    if arr.shape[0] != dim:
        fixed = np.zeros(dim, dtype=np.float32)
        n = min(dim, arr.shape[0])
        fixed[:n] = arr[:n]
        arr = fixed
    norm = float(np.linalg.norm(arr))
    if norm > 1e-12:
        arr = arr / norm
    else:
        arr[0] = 1.0
    return arr.tolist()


def fallback_deterministic_vec(text: str, dim: int) -> list[float]:
    """Deterministic unit vector fallback used only if an unmapped text is passed to mem0."""
    arr = np.zeros(dim, dtype=np.float32)
    for tok in tokenize_mixed(text):
        h = int.from_bytes(hashlib.blake2b(tok.encode("utf-8"), digest_size=8).digest(), "little")
        arr[h % dim] += 1.0 if (h & 1) == 0 else -1.0
    return normalize_vec(arr, dim)


def _build_bm25_index(docs_subset):
    if not docs_subset:
        return None, []
    tokenized = [tokenize_mixed(d["text"]) for d in docs_subset]
    return BM25Plus(tokenized), [d["id"] for d in docs_subset]


def _score_bm25(bm25, doc_ids, query_text: str, top_k: int):
    if bm25 is None or not doc_ids:
        return []
    q_tokens = tokenize_mixed(query_text)
    scores = bm25.get_scores(q_tokens)
    if len(scores) == 0:
        return []
    max_s = float(np.max(scores))
    min_s = float(np.min(scores))
    if max_s <= 1e-12 and (max_s - min_s) <= 1e-12:
        return []
    if len(scores) > 1 and (max_s - min_s) <= 1e-12:
        return []
    order_idx = sorted(range(len(scores)), key=lambda i: (-float(scores[i]), i))
    return [
        {"id": doc_ids[i], "score": round(float(scores[i]), 6)}
        for i in order_idx[:top_k]
    ]


def run_bm25_arm(documents, queries, default_top_k: int, scope_mode: str = "global_corpus"):
    t0 = time.perf_counter()
    scoped = scope_mode == "scoped_to_target_doc"

    if scoped:
        by_scope: dict[str, list[dict]] = {}
        for d in documents:
            by_scope.setdefault(str(d.get("scope") or "global"), []).append(d)
        scope_indexes = {sc: _build_bm25_index(sub) for sc, sub in by_scope.items()}
        global_bm25, global_ids = None, []
    else:
        scope_indexes = {}
        global_bm25, global_ids = _build_bm25_index(documents)

    results = []
    for q in queries:
        qt0 = time.perf_counter()
        top_k = int(q.get("topK") or default_top_k)
        if scoped:
            sc = str(q.get("scope") or "global")
            bm25_idx, doc_ids = scope_indexes.get(sc, (None, []))
            hits = _score_bm25(bm25_idx, doc_ids, q["query"], top_k)
        else:
            hits = _score_bm25(global_bm25, global_ids, q["query"], top_k)

        lat_ms = (time.perf_counter() - qt0) * 1000.0
        results.append(
            {
                "queryId": q["id"],
                "abstained": len(hits) == 0,
                "hits": hits,
                "latencyMs": round(lat_ms, 3),
            }
        )

    elapsed_ms = (time.perf_counter() - t0) * 1000.0
    return {"elapsedMs": round(elapsed_ms, 3), "scopeMode": scope_mode, "results": results}


def build_qdrant_memory_index(documents, dim: int, collection_name: str = "bench_dense"):
    client = QdrantClient(":memory:")
    client.create_collection(
        collection_name=collection_name,
        vectors_config=VectorParams(size=dim, distance=Distance.COSINE),
    )
    points = []
    for idx, d in enumerate(documents):
        vec = normalize_vec(d["vector"], dim)
        points.append(
            PointStruct(
                id=idx + 1,
                vector=vec,
                payload={"doc_id": d["id"], "scope": str(d.get("scope") or "global"), "order": idx},
            )
        )
    # Upsert in chunks for cleanliness
    batch_size = 256
    for i in range(0, len(points), batch_size):
        client.upsert(collection_name=collection_name, points=points[i : i + batch_size])
    return client


def query_qdrant(client: QdrantClient, collection_name: str, q_vec: list[float], limit: int, scope_filter: str | None = None):
    q_filter = None
    if scope_filter is not None:
        q_filter = Filter(must=[FieldCondition(key="scope", match=MatchValue(value=str(scope_filter)))])
    res = client.query_points(
        collection_name=collection_name,
        query=q_vec,
        query_filter=q_filter,
        limit=limit,
        with_payload=True,
    )
    hits = []
    for pt in res.points:
        doc_id = pt.payload.get("doc_id") if pt.payload else None
        if doc_id is not None:
            hits.append({"id": doc_id, "score": round(float(pt.score), 6)})
    return hits


def run_dense_arm(documents, queries, dim: int, default_top_k: int, scope_mode: str = "global_corpus"):
    t0 = time.perf_counter()
    scoped = scope_mode == "scoped_to_target_doc"
    client = build_qdrant_memory_index(documents, dim, "bench_dense")
    results = []
    for q in queries:
        qt0 = time.perf_counter()
        top_k = int(q.get("topK") or default_top_k)
        q_vec = normalize_vec(q["vector"], dim)
        sc = str(q.get("scope") or "global") if scoped else None
        hits = query_qdrant(client, "bench_dense", q_vec, top_k, scope_filter=sc)
        lat_ms = (time.perf_counter() - qt0) * 1000.0
        results.append(
            {
                "queryId": q["id"],
                "abstained": len(hits) == 0,
                "hits": hits,
                "latencyMs": round(lat_ms, 3),
            }
        )
    elapsed_ms = (time.perf_counter() - t0) * 1000.0
    return {"elapsedMs": round(elapsed_ms, 3), "scopeMode": scope_mode, "results": results}


def run_hybrid_rrf_arm(documents, queries, dim: int, default_top_k: int, scope_mode: str = "global_corpus", rrf_k: int = 60):
    t0 = time.perf_counter()
    scoped = scope_mode == "scoped_to_target_doc"
    doc_order = {d["id"]: idx for idx, d in enumerate(documents)}
    client = build_qdrant_memory_index(documents, dim, "bench_hybrid_rrf")

    if scoped:
        by_scope: dict[str, list[dict]] = {}
        for d in documents:
            by_scope.setdefault(str(d.get("scope") or "global"), []).append(d)
        scope_indexes = {sc: _build_bm25_index(sub) for sc, sub in by_scope.items()}
        global_bm25, global_ids = None, []
    else:
        scope_indexes = {}
        global_bm25, global_ids = _build_bm25_index(documents)

    results = []
    for q in queries:
        qt0 = time.perf_counter()
        top_k = int(q.get("topK") or default_top_k)
        cand_limit = max(top_k * 4, 40)
        sc = str(q.get("scope") or "global") if scoped else None

        # 1. BM25+ channel (strictly aligned with scope_mode)
        if scoped:
            bm25_idx, doc_ids = scope_indexes.get(sc, (None, []))
            bm25_hits = _score_bm25(bm25_idx, doc_ids, q["query"], cand_limit)
        else:
            bm25_hits = _score_bm25(global_bm25, global_ids, q["query"], cand_limit)
        bm25_ranked = [h["id"] for h in bm25_hits]

        # 2. Qdrant Dense channel (strictly aligned with scope_mode)
        q_vec = normalize_vec(q["vector"], dim)
        dense_hits = query_qdrant(client, "bench_hybrid_rrf", q_vec, cand_limit, scope_filter=sc)
        dense_ranked = [h["id"] for h in dense_hits]

        # 3. Standard Reciprocal Rank Fusion (k=60)
        fused: dict[str, float] = {}
        for rank, did in enumerate(bm25_ranked, start=1):
            fused[did] = fused.get(did, 0.0) + 1.0 / (rrf_k + rank)
        for rank, did in enumerate(dense_ranked, start=1):
            fused[did] = fused.get(did, 0.0) + 1.0 / (rrf_k + rank)

        ranked_ids = sorted(fused.keys(), key=lambda did: (-fused[did], doc_order.get(did, 0)))
        hits = [{"id": did, "score": round(float(fused[did]), 6)} for did in ranked_ids[:top_k]]

        lat_ms = (time.perf_counter() - qt0) * 1000.0
        results.append(
            {
                "queryId": q["id"],
                "abstained": len(hits) == 0,
                "hits": hits,
                "latencyMs": round(lat_ms, 3),
            }
        )

    elapsed_ms = (time.perf_counter() - t0) * 1000.0
    return {"elapsedMs": round(elapsed_ms, 3), "scopeMode": scope_mode, "results": results}


def create_offline_mem0_instance(vec_map: dict[str, list[float]], dim: int):
    """Instantiate authentic mem0.Memory backed by local Qdrant(:memory:) + SQLite(:memory:)."""
    from mem0.configs.base import MemoryConfig
    from mem0.embeddings.base import EmbeddingBase
    from mem0.memory.main import Memory
    from mem0.memory.storage import SQLiteManager
    from mem0.vector_stores.qdrant import Qdrant as Mem0Qdrant

    class PrecomputedSharedEmbedder(EmbeddingBase):
        def __init__(self, mapping: dict[str, list[float]], d: int):
            self._mapping = mapping
            self._dim = d

        def embed(self, text, memory_action=None):
            key = str(text or "")
            v = self._mapping.get(key)
            if v is not None:
                return v
            return fallback_deterministic_vec(key, self._dim)

    class OfflineGuardLLM:
        def generate_response(self, *args, **kwargs):
            raise RuntimeError("requires_llm_key: cloud LLM fact extraction is disabled in offline mode")

    mem = object.__new__(Memory)
    mem.config = MemoryConfig(history_db_path=":memory:")
    mem.embedding_model = PrecomputedSharedEmbedder(vec_map, dim)
    mem.vector_store = Mem0Qdrant(
        collection_name="mem0_v4_offline_bench",
        embedding_model_dims=dim,
        client=QdrantClient(":memory:"),
    )
    mem.llm = OfflineGuardLLM()
    mem.db = SQLiteManager(":memory:")
    mem.collection_name = "mem0_v4_offline_bench"
    mem.api_version = "v1.1"
    mem.custom_instructions = None
    mem.reranker = None
    mem._entity_store = None
    return mem


def run_mem0_local_arm(documents, queries, dim: int, default_top_k: int, scope_mode: str = "global_corpus"):
    t0 = time.perf_counter()
    scoped = scope_mode == "scoped_to_target_doc"
    vec_map: dict[str, list[float]] = {}
    for d in documents:
        vec_map[str(d["text"])] = normalize_vec(d["vector"], dim)
    for q in queries:
        vec_map[str(q["query"])] = normalize_vec(q["vector"], dim)

    mem = create_offline_mem0_instance(vec_map, dim)

    # Ingest all documents via authentic mem0.Memory.add(..., infer=False)
    for d in documents:
        scope = str(d.get("scope") or "global") if scoped else "global"
        mem.add(
            [{"role": "user", "content": d["text"]}],
            user_id=scope,
            metadata={"doc_id": d["id"]},
            infer=False,
        )

    results = []
    for q in queries:
        qt0 = time.perf_counter()
        top_k = int(q.get("topK") or default_top_k)
        scope = str(q.get("scope") or "global") if scoped else "global"
        raw = mem.search(
            q["query"],
            top_k=top_k,
            filters={"user_id": scope},
            threshold=0.0,
        )
        items = raw.get("results", []) if isinstance(raw, dict) else []
        hits = []
        seen = set()
        for it in items:
            meta = it.get("metadata") or {}
            did = meta.get("doc_id")
            if did and did not in seen:
                seen.add(did)
                hits.append({"id": did, "score": round(float(it.get("score") or 0.0), 6)})
        hits = hits[:top_k]
        lat_ms = (time.perf_counter() - qt0) * 1000.0
        results.append(
            {
                "queryId": q["id"],
                "abstained": len(hits) == 0,
                "hits": hits,
                "latencyMs": round(lat_ms, 3),
            }
        )

    elapsed_ms = (time.perf_counter() - t0) * 1000.0
    return {"elapsedMs": round(elapsed_ms, 3), "scopeMode": scope_mode, "results": results}


def run_sliding_window_arm(documents, queries, default_top_k: int, scope_mode: str = "global_corpus"):
    t0 = time.perf_counter()
    scoped = scope_mode == "scoped_to_target_doc"
    by_scope: dict[str, list[dict]] = {}
    if scoped:
        for d in documents:
            sc = str(d.get("scope") or "global")
            by_scope.setdefault(sc, []).append(d)

    results = []
    for q in queries:
        qt0 = time.perf_counter()
        top_k = int(q.get("topK") or default_top_k)
        if scoped:
            sc = str(q.get("scope") or "global")
            pool = by_scope.get(sc, [])
        else:
            pool = documents
        tail = list(pool[-top_k:]) if q.get("chronological") else list(reversed(pool[-top_k:]))
        hits = [{"id": d["id"], "score": round(1.0 / (idx + 1), 6)} for idx, d in enumerate(tail)]
        lat_ms = (time.perf_counter() - qt0) * 1000.0
        results.append(
            {
                "queryId": q["id"],
                "abstained": len(hits) == 0,
                "hits": hits,
                "latencyMs": round(lat_ms, 3),
            }
        )

    elapsed_ms = (time.perf_counter() - t0) * 1000.0
    return {"elapsedMs": round(elapsed_ms, 3), "scopeMode": scope_mode, "results": results}


def handle_probe():
    packages = {}
    for pkg in ["rank-bm25", "numpy", "qdrant-client", "mem0ai"]:
        try:
            packages[pkg] = importlib.metadata.version(pkg)
        except Exception:
            packages[pkg] = None

    mem0_ready = False
    mem0_detail = None
    try:
        mem = create_offline_mem0_instance(
            {"probe doc": [1.0, 0.0, 0.0, 0.0], "probe query": [1.0, 0.0, 0.0, 0.0]},
            4,
        )
        mem.add([{"role": "user", "content": "probe doc"}], user_id="probe", metadata={"doc_id": "p1"}, infer=False)
        sr = mem.search("probe query", top_k=1, filters={"user_id": "probe"}, threshold=0.0)
        mem0_ready = bool(sr and sr.get("results") and sr["results"][0].get("metadata", {}).get("doc_id") == "p1")
        mem0_detail = "authentic_mem0_memory_qdrant_local_infer_false"
    except Exception as exc:
        mem0_ready = False
        mem0_detail = f"error: {type(exc).__name__}: {exc}"

    return {
        "ok": True,
        "pythonVersion": sys.version.split()[0],
        "packages": packages,
        "bm25Ready": packages.get("rank-bm25") is not None,
        "qdrantLocalReady": packages.get("qdrant-client") is not None,
        "mem0OfflineReady": mem0_ready,
        "mem0OfflineDetail": mem0_detail,
    }


def handle_evaluate_retrieval(payload):
    arms = payload.get("arms") or []
    documents = payload.get("documents") or []
    queries = payload.get("queries") or []
    dim = int(payload.get("dimension") or 128)
    default_top_k = int(payload.get("defaultTopK") or 6)
    scope_mode = str(payload.get("scopeMode") or "global_corpus")
    if scope_mode not in ("scoped_to_target_doc", "global_corpus"):
        raise ValueError(f"Unsupported scopeMode: {scope_mode}")

    out_arms = {}
    for arm_id in arms:
        if arm_id == "bm25":
            out_arms[arm_id] = run_bm25_arm(documents, queries, default_top_k, scope_mode=scope_mode)
        elif arm_id == "dense":
            out_arms[arm_id] = run_dense_arm(documents, queries, dim, default_top_k, scope_mode=scope_mode)
        elif arm_id == "hybrid_rrf":
            out_arms[arm_id] = run_hybrid_rrf_arm(documents, queries, dim, default_top_k, scope_mode=scope_mode)
        elif arm_id == "mem0_local":
            out_arms[arm_id] = run_mem0_local_arm(documents, queries, dim, default_top_k, scope_mode=scope_mode)
        elif arm_id == "sliding_window":
            out_arms[arm_id] = run_sliding_window_arm(documents, queries, default_top_k, scope_mode=scope_mode)
        else:
            raise ValueError(f"Unsupported Python competitor arm: {arm_id}")

    return {"ok": True, "track": payload.get("track"), "scopeMode": scope_mode, "arms": out_arms}


def main():
    orig_stdout = sys.stdout
    buf_err = io.StringIO()
    try:
        raw_in = sys.stdin.read()
        payload = json.loads(raw_in)
        cmd = payload.get("command")
        with contextlib.redirect_stdout(buf_err):
            if cmd == "probe":
                res = handle_probe()
            elif cmd == "evaluate_retrieval":
                res = handle_evaluate_retrieval(payload)
            else:
                res = {"ok": False, "error": f"Unknown command: {cmd}"}
    except Exception as exc:
        res = {"ok": False, "error": f"{type(exc).__name__}: {exc}"}

    orig_stdout.write(json.dumps(res, ensure_ascii=False))
    orig_stdout.flush()


if __name__ == "__main__":
    main()
