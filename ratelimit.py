"""In-memory per-key sliding-window rate limiter for inbound API requests.

ponytail: process-local dict — fine for a single-process deploy. Behind
multiple workers each has its own window; use Redis if you need shared limits.
"""
import os
import threading
import time

# Max requests per key within WINDOW seconds. LIMIT <= 0 disables limiting.
LIMIT = int(os.environ.get("RATE_LIMIT", "10"))
WINDOW = float(os.environ.get("RATE_WINDOW", "60"))

_lock = threading.Lock()
_hits: dict[str, list[float]] = {}


def allow(key: str) -> bool:
    """Record a hit for key; return False if it exceeds LIMIT within WINDOW."""
    if LIMIT <= 0:
        return True
    now = time.monotonic()
    cutoff = now - WINDOW
    with _lock:
        q = [t for t in _hits.get(key, ()) if t > cutoff]
        if len(q) >= LIMIT:
            _hits[key] = q  # keep pruned window even when rejecting
            return False
        q.append(now)
        _hits[key] = q
        return True


if __name__ == "__main__":
    import ratelimit  # exercise via module globals so env overrides apply

    ratelimit.LIMIT = 3
    ratelimit.WINDOW = 100.0
    ratelimit._hits.clear()
    assert [ratelimit.allow("a") for _ in range(5)] == [True, True, True, False, False]
    assert ratelimit.allow("b") is True  # separate key unaffected
    ratelimit.LIMIT = 0
    assert all(ratelimit.allow("a") for _ in range(10))  # disabled → always allow
    print("ratelimit self-check ok")
