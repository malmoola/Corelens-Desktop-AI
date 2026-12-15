"""The one error a session raises: a contract status and a message, and
anything else the answer should say beside them (`ssh_answered`, …)."""
from __future__ import annotations


class SessionError(Exception):
    def __init__(self, status: str, message: str, **extra):
        super().__init__(message)
        self.status = status
        self.extra = extra
