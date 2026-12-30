"""SQLite WAL 4-state handoff and disconnect recovery ledger.

Pure stdlib offline ledger: no network, no credentials, no automatic retries.
States: NO_RECORD | LOCAL_EFFECT_FOUND | ACK_VERIFIED | RECONCILE_ONLY.
"""
from __future__ import annotations

from dataclasses import asdict, dataclass
from hashlib import sha256
import json
import re
import sqlite3
import time
from typing import Any

VALID_SIGNALS = ("Reconnecting 5/5", "disconnect", "resume")
_ALIAS_RE = re.compile(r"[a-z][a-z0-9_-]{0,63}")
_HASH_RE = re.compile(r"[a-f0-9]{64}")


class Refused(ValueError):
    """Raised when an order, grant, receipt, or replay violates ledger invariants."""


def digest(value: Any) -> str:
    data = json.dumps(value, sort_keys=True, ensure_ascii=True, separators=(",", ":"))
    return sha256(data.encode("ascii")).hexdigest()


def _check(condition: bool, reason: str) -> None:
    if not condition:
        raise Refused(reason)


def _is_hash(value: Any) -> bool:
    return type(value) is str and _HASH_RE.fullmatch(value) is not None


@dataclass(frozen=True)
class Order:
    version: int
    project: str
    task: str
    round: int
    action: str
    resource: str
    input_sha256: str
    source: str
    target: str
    call: str
    scope: str

    def __post_init__(self) -> None:
        _check(type(self.version) is int and self.version == 1, "unsupported version")
        _check(type(self.round) is int and 0 < self.round < 2**63, "invalid round")
        for field in (self.project, self.task, self.resource, self.source, self.target, self.call):
            _check(
                type(field) is str and _ALIAS_RE.fullmatch(field) is not None,
                "canonical alias required",
            )
        _check(self.source != self.target and _is_hash(self.input_sha256), "invalid binding")
        _check(
            (self.action, self.scope)
            in (("mock-put", "local-only"), ("external-observation", "read-only")),
            "unsupported action or scope",
        )

    @property
    def binding(self) -> str:
        return digest(asdict(self))

    @property
    def key(self) -> str:
        return digest([self.project, self.task, self.round, self.action, self.resource])


@dataclass(frozen=True)
class Grant:
    """Host-only snapshot, refreshed for each operation. Never parse from job payloads."""

    binding: str
    allowed: bool
    expires_utc: int


@dataclass(frozen=True)
class Receipt:
    version: int
    binding: str
    issuer: str
    evidence_sha256: str


class Ledger:
    def __init__(self, path: str, *, wal: bool = True, read_only: bool = False):
        self.path = str(path)
        self.read_only = bool(read_only)
        if self.read_only:
            if self.path == ":memory:":
                raise ValueError("read_only requires an existing file path")
            from pathlib import Path as _P
            fp = _P(self.path)
            if not fp.is_file():
                raise FileNotFoundError(f"handoff ledger not found: {self.path}")
            self.db = sqlite3.connect(f"file:{fp.resolve().as_posix()}?mode=ro", uri=True, timeout=5.0)
            return
        self.db = sqlite3.connect(self.path, timeout=5.0)
        if wal and self.path != ":memory:":
            self.db.execute("PRAGMA journal_mode=WAL")
        self.db.execute("PRAGMA foreign_keys=ON")
        self.db.executescript(
            """
            CREATE TABLE IF NOT EXISTS orders(
              id TEXT PRIMARY KEY,
              call TEXT UNIQUE NOT NULL,
              binding TEXT UNIQUE NOT NULL,
              body TEXT NOT NULL,
              evidence TEXT
            );
            CREATE TABLE IF NOT EXISTS mock_objects(
              id TEXT PRIMARY KEY REFERENCES orders(id),
              proof TEXT NOT NULL
            );
            """
        )

    def __enter__(self) -> "Ledger":
        return self

    def __exit__(self, *exc) -> None:
        self.close()

    def close(self) -> None:
        self.db.close()

    def _row(self, order: Order):
        row = self.db.execute(
            "SELECT binding, evidence FROM orders WHERE id=? OR call=?",
            (order.key, order.call),
        ).fetchone()
        if row:
            _check(row[0] == order.binding, "conflicting order or reused call")
        return row

    def register(
        self, order: Order, grant: Grant, *, sender: str, now_utc: float | None = None
    ) -> Receipt | None:
        now = time.time() if now_utc is None else now_utc
        with self.db:
            self.db.execute("BEGIN IMMEDIATE")
            _check(sender == order.source, "wrong source")
            _check(
                type(grant) is Grant
                and grant.allowed is True
                and grant.binding == order.binding
                and type(grant.expires_utc) is int
                and grant.expires_utc > now,
                "grant denied or expired",
            )
            _check(self._row(order) is None, "replay")
            self.db.execute(
                "INSERT INTO orders VALUES(?, ?, ?, ?, NULL)",
                (order.key, order.call, order.binding, json.dumps(asdict(order))),
            )
            if order.action == "mock-put":
                proof = digest(["mock-object-v1", order.binding, order.input_sha256])
                self.db.execute("INSERT INTO mock_objects VALUES(?, ?)", (order.key, proof))
                return Receipt(1, order.binding, order.target, proof)
            return None

    def acknowledge(self, order: Order, receipt: Receipt, *, observed_issuer: str) -> None:
        with self.db:
            self.db.execute("BEGIN IMMEDIATE")
            row = self._row(order)
            _check(row is not None and row[1] is None, "unknown or already acknowledged")
            proof = self.db.execute(
                "SELECT proof FROM mock_objects WHERE id=?", (order.key,)
            ).fetchone()
            _check(
                proof is not None
                and type(receipt) is Receipt
                and type(receipt.version) is int
                and receipt.version == 1
                and receipt.binding == order.binding
                and receipt.issuer == observed_issuer == order.target
                and receipt.evidence_sha256 == proof[0],
                "receipt not verified",
            )
            self.db.execute("UPDATE orders SET evidence=? WHERE id=?", (proof[0], order.key))

    def status(self, order: Order) -> dict[str, Any]:
        with self.db:
            self.db.execute("BEGIN")
            row = self._row(order)
            if not row:
                return {"state": "NO_RECORD"}
            if order.action == "external-observation":
                return {"state": "RECONCILE_ONLY"}
            proof = self.db.execute(
                "SELECT proof FROM mock_objects WHERE id=?", (order.key,)
            ).fetchone()
            expected = digest(["mock-object-v1", order.binding, order.input_sha256])
            _check(
                proof is not None and proof[0] == expected and row[1] in (None, proof[0]),
                "inconsistent local evidence",
            )
            return {
                "state": "ACK_VERIFIED" if row[1] else "LOCAL_EFFECT_FOUND",
                "evidence_sha256": proof[0],
            }

    def summary(self) -> dict[str, Any]:
        with self.db:
            total = self.db.execute("SELECT COUNT(*) FROM orders").fetchone()[0]
            acked = self.db.execute(
                "SELECT COUNT(*) FROM orders WHERE evidence IS NOT NULL"
            ).fetchone()[0]
            rows = self.db.execute(
                "SELECT body, evidence FROM orders ORDER BY rowid DESC LIMIT 20"
            ).fetchall()
        states = {"ACK_VERIFIED": 0, "LOCAL_EFFECT_FOUND": 0, "RECONCILE_ONLY": 0}
        for body_json, ev in rows:
            body = json.loads(body_json)
            if body.get("action") == "external-observation":
                states["RECONCILE_ONLY"] += 1
            elif ev:
                states["ACK_VERIFIED"] += 1
            else:
                states["LOCAL_EFFECT_FOUND"] += 1
        return {"total_orders": total, "acked_orders": acked, "recent_states": states}


def diagnose(ledger: Ledger, order: Order, signal: str) -> dict[str, Any]:
    """Read-only diagnostic. A transport signal never authorizes a retry."""
    _check(signal in VALID_SIGNALS, "unknown signal")
    current = ledger.status(order)
    return {
        **current,
        "signal": signal,
        "automatic_retry": False,
        "release_authorized": False,
    }
