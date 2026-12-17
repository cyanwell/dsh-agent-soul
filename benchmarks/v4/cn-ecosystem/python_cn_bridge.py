#!/usr/bin/env python3
"""
benchmarks/v4/cn-ecosystem/python_cn_bridge.py

Unified same-ruler Python execution bridge for CN & International open-source
memory plugins under AgentSoul Unified Benchmark v4.0:
  - dsh_local_memory   : jiunian920/dsh-local-memory (v2.0.0, SQLite WAL + FTS5 + BGE-512d RRF + 90d half-life)
  - dsh_memory_lingshu : FuRongJun-1999/dsh-memory (v0.12.1, MdCGOS contextual layer + native multi-path RRF)
  - reme               : agentscope-ai/ReMe (v0.4.3, native BM25Index + RegexTokenizer + BGE-512d cosine fusion)
  - memsearch          : zilliztech/memsearch (v0.4.30, native MilvusStore / milvus-lite Hybrid Dense+BM25 RRF)
  - simplemem          : aiming-lab/SimpleMem (native LanceDBVectorStoreBackend + BGE-512d + lexical multi-view)
  - mem0_local, hybrid_rrf, dense, bm25, sliding_window : delegated to verified python_competitors_bridge.py

Zero cloud API keys, zero C: drive writes, zero modification to competitor source code.
"""

import asyncio
import contextlib
import importlib.util
import io
import json
import logging
import os
import re
import shutil
import sys
import time
import uuid
import warnings
from pathlib import Path

os.environ["MEM0_TELEMETRY"] = "False"
os.environ["POSTHOG_DISABLED"] = "true"
os.environ["DO_NOT_TRACK"] = "1"
warnings.filterwarnings("ignore")
logging.disable(logging.WARNING)

import numpy as np

REPO_ROOT = Path(__file__).resolve().parents[3]
BENCH_ROOT = Path(os.environ.get("BENCH_ROOT") or (REPO_ROOT.parent / "bench"))
CN_PLUGINS_ROOT = BENCH_ROOT / "cn-plugins"
WORK_TMP_ROOT = BENCH_ROOT / ".tmp" / "cn-py-runs"
WORK_TMP_ROOT.mkdir(parents=True, exist_ok=True)

# Import existing verified competitor bridge for classic/international baselines
COMP_BRIDGE_DIR = Path(__file__).resolve().parent.parent / "competitors"
sys.path.insert(0, str(COMP_BRIDGE_DIR))
import python_competitors_bridge as base_bridge  # noqa: E402


def norm_vec(vec, dim: int) -> np.ndarray:
    arr = np.asarray(vec, dtype=np.float32)
    if arr.shape[0] != dim:
        fixed = np.zeros(dim, dtype=np.float32)
        n = min(dim, arr.shape[0])
        fixed[:n] = arr[:n]
        arr = fixed
    nrm = float(np.linalg.norm(arr))
    if nrm > 1e-12:
        arr = arr / nrm
    else:
        arr[0] = 1.0
    return arr.astype("<f4")


def extract_keywords_simple(text: str, limit: int = 16) -> list[str]:
    toks = base_bridge.tokenize_mixed(text)
    seen = []
    seen_set = set()
    for t in toks:
        if len(t) >= 2 and t not in seen_set:
            seen_set.add(t)
            seen.append(t)
            if len(seen) >= limit:
                break
    return seen


# ---------------------------------------------------------------------------
# 1. jiunian920/dsh-local-memory (v2.0.0)
# ---------------------------------------------------------------------------

class SharedBgeModelForDlm:
    """Duck-typed Embedder adapter passing precomputed shared BGE-512d vectors into dsh-local-memory."""
    def __init__(self, vec_map: dict[str, np.ndarray], dim: int):
        self.np = np
        self._vec_map = vec_map
        self._dim = dim

    def encode(self, texts):
        out = []
        for t in texts:
            v = self._vec_map.get(str(t))
            if v is None:
                v = norm_vec(base_bridge.fallback_deterministic_vec(str(t), self._dim), self._dim)
            out.append(v)
        return np.vstack(out).astype("<f4")


def run_dsh_local_memory(documents, queries, dim: int, default_top_k: int, scope_mode: str):
    dlm_dir = str(CN_PLUGINS_ROOT / "dsh-local-memory")
    if dlm_dir not in sys.path:
        sys.path.insert(0, dlm_dir)
    import memory as dlm_mem
    import vectors as dlm_vec

    run_dir = WORK_TMP_ROOT / f"dlm-{uuid.uuid4().hex[:10]}"
    run_dir.mkdir(parents=True, exist_ok=True)
    scoped = scope_mode == "scoped_to_target_doc"

    t0 = time.perf_counter()
    dbs = {}
    id_maps = {}
    try:
        by_scope: dict[str, list[dict]] = {}
        for d in documents:
            sc = str(d.get("scope") or "global") if scoped else "global"
            by_scope.setdefault(sc, []).append(d)

        for s_idx, (sc, docs) in enumerate(by_scope.items()):
            db_path = run_dir / f"dlm_{s_idx}.sqlite3"
            db = dlm_mem.open_db(db_path, actor="bench", create=True)
            dbs[sc] = db
            entries = []
            id_by_locator = {}
            doc_vec_by_locator = {}
            for idx, d in enumerate(docs):
                loc = f"doc-{idx}"
                ts = d.get("timestamp") or "2026-12-01T00:00:00Z"
                body = str(d.get("text") or "").strip() or "(empty)"
                entries.append({
                    "source": "bench",
                    "session": "s0",
                    "locator": loc,
                    "timestamp": ts,
                    "role": "assistant",
                    "kind": "transcript",
                    "body": body,
                })
                id_by_locator[loc] = d["id"]
                if d.get("vector") is not None:
                    doc_vec_by_locator[loc] = norm_vec(d["vector"], dim).tobytes()
            dlm_mem.ingest(db, entries)
            if doc_vec_by_locator:
                with dlm_mem.writer(db):
                    rows = db.execute("SELECT id, locator FROM messages").fetchall()
                    updates = []
                    for r in rows:
                        vbytes = doc_vec_by_locator.get(r["locator"])
                        if vbytes is not None:
                            updates.append((vbytes, dlm_vec.MODEL_ID, r["id"]))
                    db.executemany("UPDATE chunks SET vector=?, model_id=? WHERE message_id=?", updates)
            id_maps[sc] = id_by_locator

        index_ms = (time.perf_counter() - t0) * 1000.0

        # Build query vector map for duck-typed model
        q_vec_map = {}
        for q in queries:
            q_str = (str(q.get("query") or "").strip() or "query")[:300]
            if q.get("vector") is not None:
                q_vec_map[q_str] = norm_vec(q["vector"], dim)
        model_adapter = SharedBgeModelForDlm(q_vec_map, dim) if q_vec_map else None

        results = []
        for q in queries:
            qt0 = time.perf_counter()
            top_k = min(20, max(1, int(q.get("topK") or default_top_k)))
            q_str = (str(q.get("query") or "").strip() or "query")[:300]
            sc = str(q.get("scope") or "global") if scoped else "global"
            db = dbs.get(sc)
            imap = id_maps.get(sc, {})
            hits = []
            if db is not None:
                raw_hits = dlm_mem.search(db, q_str, limit=top_k, model=model_adapter)
                for h in raw_hits:
                    orig_id = imap.get(h.get("locator"))
                    if orig_id is not None:
                        hits.append({"id": orig_id, "score": round(float(h.get("score") or 0.0), 6)})

            lat_ms = (time.perf_counter() - qt0) * 1000.0
            results.append({
                "queryId": q["id"],
                "abstained": len(hits) == 0,
                "hits": hits,
                "latencyMs": round(lat_ms, 3),
            })

        total_ms = (time.perf_counter() - t0) * 1000.0
        return {
            "elapsedMs": round(total_ms, 3),
            "indexMs": round(index_ms, 3),
            "scopeMode": scope_mode,
            "results": results,
        }
    finally:
        for db in dbs.values():
            try:
                db.close()
            except Exception:
                pass
        shutil.rmtree(run_dir, ignore_errors=True)


# ---------------------------------------------------------------------------
# 2. FuRongJun-1999/dsh-memory (Lingshu v0.12.1)
# ---------------------------------------------------------------------------

def run_dsh_memory_lingshu(documents, queries, default_top_k: int, scope_mode: str):
    ls_dir = str(CN_PLUGINS_ROOT / "dsh-memory")
    if ls_dir not in sys.path:
        sys.path.insert(0, ls_dir)
    from md_cg.mdcos import MdCGOS

    run_dir = WORK_TMP_ROOT / f"lingshu-{uuid.uuid4().hex[:10]}"
    run_dir.mkdir(parents=True, exist_ok=True)
    scoped = scope_mode == "scoped_to_target_doc"

    t0 = time.perf_counter()
    try:
        # Create isolated MdCGOS store per scope (or one global store)
        stores = {}
        id_maps = {}

        def get_store(sc: str):
            if sc not in stores:
                safe_sc = re.sub(r"[^A-Za-z0-9._-]+", "_", sc)[:40] + f"_{len(stores)}"
                sdir = run_dir / safe_sc
                sdir.mkdir(parents=True, exist_ok=True)
                stores[sc] = MdCGOS(str(sdir), actor="bench")
                id_maps[sc] = {}
            return stores[sc], id_maps[sc]

        for idx, d in enumerate(documents):
            sc = str(d.get("scope") or "global") if scoped else "global"
            cg, imap = get_store(sc)
            nid = f"n{idx:05d}"
            imap[nid] = d["id"]
            body = str(d.get("text") or "").strip() or "(empty)"
            # Write to contextual layer (standard non-gated episodic/contextual path)
            cg.add(nid, body, layer="contextual")

        index_ms = (time.perf_counter() - t0) * 1000.0

        results = []
        for q in queries:
            qt0 = time.perf_counter()
            top_k = max(1, int(q.get("topK") or default_top_k))
            sc = str(q.get("scope") or "global") if scoped else "global"
            cg = stores.get(sc)
            imap = id_maps.get(sc, {})
            hits = []
            if cg is not None:
                q_str = str(q.get("query") or "").strip()
                try:
                    raw_hits, _meta = cg.search_rrf(q_str, k=top_k, layer="contextual", record=False)
                except Exception:
                    try:
                        raw_hits, _meta = cg.search(q_str, k=top_k)
                    except Exception:
                        raw_hits = []
                for rank, item in enumerate(raw_hits or []):
                    rec = item[0] if isinstance(item, tuple) else item
                    score = float(item[1]) if isinstance(item, tuple) and len(item) > 1 and isinstance(item[1], (int, float)) else (1.0 / (rank + 1))
                    nid = rec.get("id") if isinstance(rec, dict) else None
                    orig_id = imap.get(nid)
                    if orig_id is not None:
                        hits.append({"id": orig_id, "score": round(score, 6)})

            lat_ms = (time.perf_counter() - qt0) * 1000.0
            results.append({
                "queryId": q["id"],
                "abstained": len(hits) == 0,
                "hits": hits[:top_k],
                "latencyMs": round(lat_ms, 3),
            })

        total_ms = (time.perf_counter() - t0) * 1000.0
        return {
            "elapsedMs": round(total_ms, 3),
            "indexMs": round(index_ms, 3),
            "scopeMode": scope_mode,
            "results": results,
        }
    finally:
        shutil.rmtree(run_dir, ignore_errors=True)


# ---------------------------------------------------------------------------
# 3. agentscope-ai/ReMe (v0.4.3 — BM25Index + RegexTokenizer + BGE-512d hybrid)
# ---------------------------------------------------------------------------

async def _run_reme_async(documents, queries, dim: int, default_top_k: int, scope_mode: str):
    reme_dir = str(CN_PLUGINS_ROOT / "ReMe")
    if reme_dir not in sys.path:
        sys.path.insert(0, reme_dir)
    from reme.components.keyword_index.bm25_index import BM25Index
    from reme.components.tokenizer.regex_tokenizer import RegexTokenizer
    from reme.utils.similarity_utils import batch_cosine_similarity

    run_dir = WORK_TMP_ROOT / f"reme-{uuid.uuid4().hex[:10]}"
    run_dir.mkdir(parents=True, exist_ok=True)
    scoped = scope_mode == "scoped_to_target_doc"

    t0 = time.perf_counter()
    try:
        by_scope: dict[str, list[dict]] = {}
        for d in documents:
            sc = str(d.get("scope") or "global") if scoped else "global"
            by_scope.setdefault(sc, []).append(d)

        scope_state = {}
        for sc, docs in by_scope.items():
            tok = RegexTokenizer(name="tok", workspace_dir=str(run_dir))
            bm25 = BM25Index(name=f"bm25_{len(scope_state)}", workspace_dir=str(run_dir))
            bm25.tokenizer = tok
            await bm25.add_docs({d["id"]: str(d.get("text") or "") for d in docs})
            doc_ids = [d["id"] for d in docs]
            mat = np.vstack([norm_vec(d["vector"], dim) for d in docs]) if docs and docs[0].get("vector") is not None else None
            scope_state[sc] = (bm25, doc_ids, mat)

        index_ms = (time.perf_counter() - t0) * 1000.0

        results = []
        for q in queries:
            qt0 = time.perf_counter()
            top_k = max(1, int(q.get("topK") or default_top_k))
            sc = str(q.get("scope") or "global") if scoped else "global"
            st = scope_state.get(sc)
            hits = []
            if st is not None:
                bm25, doc_ids, mat = st
                pool_k = max(top_k * 4, 24)
                lex_map = await bm25.retrieve(str(q.get("query") or ""), limit=pool_k)
                # Normalize BM25 scores + combine with ReMe batch_cosine_similarity (0.5/0.5 RRF or weighted sum per ReMe hybrid)
                fused: dict[str, float] = {}
                for rank, (did, _sc) in enumerate(lex_map.items(), 1):
                    fused[did] = fused.get(did, 0.0) + 1.0 / (60.0 + rank)
                if mat is not None and q.get("vector") is not None:
                    qvec = norm_vec(q["vector"], dim).reshape(1, -1)
                    sims = batch_cosine_similarity(qvec, mat)[0]
                    order = np.argsort(-sims)[:pool_k]
                    for rank, idx in enumerate(order, 1):
                        did = doc_ids[int(idx)]
                        fused[did] = fused.get(did, 0.0) + 1.0 / (60.0 + rank)
                ranked = sorted(fused.items(), key=lambda kv: (-kv[1], kv[0]))[:top_k]
                hits = [{"id": did, "score": round(float(sc_val), 6)} for did, sc_val in ranked]

            lat_ms = (time.perf_counter() - qt0) * 1000.0
            results.append({
                "queryId": q["id"],
                "abstained": len(hits) == 0,
                "hits": hits,
                "latencyMs": round(lat_ms, 3),
            })

        total_ms = (time.perf_counter() - t0) * 1000.0
        return {
            "elapsedMs": round(total_ms, 3),
            "indexMs": round(index_ms, 3),
            "scopeMode": scope_mode,
            "results": results,
        }
    finally:
        shutil.rmtree(run_dir, ignore_errors=True)


def run_reme(documents, queries, dim: int, default_top_k: int, scope_mode: str):
    return asyncio.run(_run_reme_async(documents, queries, dim, default_top_k, scope_mode))


# ---------------------------------------------------------------------------
# 4. zilliztech/memsearch (v0.4.30 — MilvusStore Hybrid Dense + BM25 RRF)
# ---------------------------------------------------------------------------

def run_memsearch(documents, queries, dim: int, default_top_k: int, scope_mode: str):
    ms_dir = str(CN_PLUGINS_ROOT / "memsearch" / "src")
    if ms_dir not in sys.path:
        sys.path.insert(0, ms_dir)
    from memsearch.store import MilvusStore

    run_dir = WORK_TMP_ROOT / f"memsearch-{uuid.uuid4().hex[:10]}"
    run_dir.mkdir(parents=True, exist_ok=True)
    scoped = scope_mode == "scoped_to_target_doc"

    t0 = time.perf_counter()
    ms = MilvusStore(
        uri=str(run_dir / "milvus.db"),
        collection=f"bench_{uuid.uuid4().hex[:8]}",
        dimension=dim,
        _create_if_missing=True,
    )
    try:
        id_by_hash = {}
        chunks = []
        for idx, d in enumerate(documents):
            ch_hash = f"c{idx:06d}"
            id_by_hash[ch_hash] = d["id"]
            sc = str(d.get("scope") or "global")
            chunks.append({
                "chunk_hash": ch_hash,
                "embedding": norm_vec(d["vector"], dim).tolist(),
                "content": str(d.get("text") or "")[:65000],
                "source": sc,
                "heading": "",
                "heading_level": 0,
                "start_line": idx + 1,
                "end_line": idx + 1,
            })
        # Upsert in batches of 128
        for i in range(0, len(chunks), 128):
            ms.upsert(chunks[i : i + 128])
        index_ms = (time.perf_counter() - t0) * 1000.0

        results = []
        for q in queries:
            qt0 = time.perf_counter()
            top_k = max(1, int(q.get("topK") or default_top_k))
            qvec = norm_vec(q["vector"], dim).tolist()
            qtxt = str(q.get("query") or "")
            flt = ""
            if scoped:
                sc = str(q.get("scope") or "global").replace("\\", "\\\\").replace('"', '\\"')
                flt = f'source == "{sc}"'
            try:
                raw_hits = ms.search(qvec, query_text=qtxt, top_k=top_k, filter_expr=flt)
            except Exception:
                raw_hits = []
            hits = []
            for h in raw_hits or []:
                ch_hash = h.get("chunk_hash")
                orig_id = id_by_hash.get(ch_hash)
                if orig_id is not None:
                    hits.append({"id": orig_id, "score": round(float(h.get("score") or 0.0), 6)})

            lat_ms = (time.perf_counter() - qt0) * 1000.0
            results.append({
                "queryId": q["id"],
                "abstained": len(hits) == 0,
                "hits": hits[:top_k],
                "latencyMs": round(lat_ms, 3),
            })

        total_ms = (time.perf_counter() - t0) * 1000.0
        return {
            "elapsedMs": round(total_ms, 3),
            "indexMs": round(index_ms, 3),
            "scopeMode": scope_mode,
            "results": results,
        }
    finally:
        try:
            ms.close()
        except Exception:
            pass
        shutil.rmtree(run_dir, ignore_errors=True)


# ---------------------------------------------------------------------------
# 5. aiming-lab/SimpleMem (LanceDBVectorStoreBackend + BGE-512d Multi-View)
# ---------------------------------------------------------------------------

def run_simplemem(documents, queries, dim: int, default_top_k: int, scope_mode: str):
    sm_dir = str(CN_PLUGINS_ROOT / "SimpleMem")
    if sm_dir not in sys.path:
        sys.path.insert(0, sm_dir)
    from simplemem.core.database.vector_store_backend import LanceDBVectorStoreBackend, VectorStoreRecord

    run_dir = WORK_TMP_ROOT / f"simplemem-{uuid.uuid4().hex[:10]}"
    run_dir.mkdir(parents=True, exist_ok=True)
    scoped = scope_mode == "scoped_to_target_doc"

    t0 = time.perf_counter()
    try:
        by_scope: dict[str, list[dict]] = {}
        for d in documents:
            sc = str(d.get("scope") or "global") if scoped else "global"
            by_scope.setdefault(sc, []).append(d)

        backends = {}
        for sc, docs in by_scope.items():
            safe_tbl = f"sm_{len(backends)}"
            be = LanceDBVectorStoreBackend(
                db_path=str(run_dir / safe_tbl),
                table_name="memory_entries",
                vector_dimension=dim,
            )
            recs = [
                VectorStoreRecord(
                    entry_id=d["id"],
                    vector=norm_vec(d["vector"], dim).tolist(),
                    metadata={
                        "lossless_restatement": str(d.get("text") or ""),
                        "keywords": extract_keywords_simple(str(d.get("text") or ""), limit=16),
                        "timestamp": str(d.get("timestamp") or ""),
                        "location": sc,
                        "persons": [],
                        "entities": [],
                        "topic": sc,
                    },
                )
                for d in docs
            ]
            if recs:
                be.insert(recs)
            backends[sc] = be

        index_ms = (time.perf_counter() - t0) * 1000.0

        results = []
        for q in queries:
            qt0 = time.perf_counter()
            top_k = max(1, int(q.get("topK") or default_top_k))
            sc = str(q.get("scope") or "global") if scoped else "global"
            be = backends.get(sc)
            hits = []
            if be is not None and be.count() > 0:
                qvec = norm_vec(q["vector"], dim).tolist()
                sem_res = be.semantic_search(qvec, top_k=top_k * 2)
                q_kws = extract_keywords_simple(str(q.get("query") or ""), limit=8)
                kw_res = []
                if q_kws:
                    try:
                        kw_res = be.keyword_search(q_kws, top_k=top_k)
                    except Exception:
                        kw_res = []
                # SimpleMem Section 3.3 multi-view merge (semantic + lexical RRF)
                fused: dict[str, float] = {}
                for rank, r in enumerate(sem_res or [], 1):
                    fused[r.entry_id] = fused.get(r.entry_id, 0.0) + 1.0 / (60.0 + rank)
                for rank, r in enumerate(kw_res or [], 1):
                    fused[r.entry_id] = fused.get(r.entry_id, 0.0) + 0.7 / (60.0 + rank)
                ranked = sorted(fused.items(), key=lambda kv: (-kv[1], kv[0]))[:top_k]
                hits = [{"id": eid, "score": round(float(sc_val), 6)} for eid, sc_val in ranked]

            lat_ms = (time.perf_counter() - qt0) * 1000.0
            results.append({
                "queryId": q["id"],
                "abstained": len(hits) == 0,
                "hits": hits[:top_k],
                "latencyMs": round(lat_ms, 3),
            })

        total_ms = (time.perf_counter() - t0) * 1000.0
        return {
            "elapsedMs": round(total_ms, 3),
            "indexMs": round(index_ms, 3),
            "scopeMode": scope_mode,
            "results": results,
        }
    finally:
        shutil.rmtree(run_dir, ignore_errors=True)


def handle_request(payload: dict) -> dict:
    cmd = payload.get("command")
    if cmd == "probe":
        return {"ok": True, "pythonVersion": sys.version.split()[0]}

    if cmd != "evaluate_retrieval":
        return {"ok": False, "error": f"Unknown command: {cmd}"}

    arms = payload.get("arms") or []
    documents = payload.get("documents") or []
    queries = payload.get("queries") or []
    dim = int(payload.get("dimension") or 512)
    default_top_k = int(payload.get("defaultTopK") or 6)
    scope_mode = str(payload.get("scopeMode") or "global_corpus")

    out_arms = {}
    base_arms = [a for a in arms if a in ("bm25", "dense", "hybrid_rrf", "mem0_local", "sliding_window")]
    if base_arms:
        sub_res = base_bridge.handle_evaluate_retrieval({
            "command": "evaluate_retrieval",
            "track": payload.get("track"),
            "scopeMode": scope_mode,
            "arms": base_arms,
            "dimension": dim,
            "defaultTopK": default_top_k,
            "documents": documents,
            "queries": queries,
        })
        if sub_res.get("ok"):
            out_arms.update(sub_res.get("arms") or {})

    for arm in arms:
        if arm in out_arms:
            continue
        if arm == "dsh_local_memory":
            out_arms[arm] = run_dsh_local_memory(documents, queries, dim, default_top_k, scope_mode)
        elif arm == "dsh_memory_lingshu":
            out_arms[arm] = run_dsh_memory_lingshu(documents, queries, default_top_k, scope_mode)
        elif arm == "reme":
            out_arms[arm] = run_reme(documents, queries, dim, default_top_k, scope_mode)
        elif arm == "memsearch":
            out_arms[arm] = run_memsearch(documents, queries, dim, default_top_k, scope_mode)
        elif arm == "simplemem":
            out_arms[arm] = run_simplemem(documents, queries, dim, default_top_k, scope_mode)
        else:
            out_arms[arm] = {"error": f"Unknown Python arm: {arm}"}

    return {"ok": True, "arms": out_arms}


def main():
    raw = sys.stdin.read()
    payload = json.loads(raw) if raw.strip() else {}
    buf_out = io.StringIO()
    with contextlib.redirect_stdout(buf_out):
        resp = handle_request(payload)
    sys.stdout.write(json.dumps(resp, ensure_ascii=False))
    sys.stdout.flush()


if __name__ == "__main__":
    main()
