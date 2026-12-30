"""Public alias module for guarded memory recall (re-exports `kernel.recall`)."""
from .recall import Record, Result, recall

__all__ = ["Record", "Result", "recall"]
