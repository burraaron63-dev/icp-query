"""Stateless graphic captcha: the answer is bound into an HMAC token, so no
server-side session store is needed. Verification never sees the plaintext code
back — it re-signs the user's answer and compares signatures.

ponytail: token is replayable until it expires (no single-use store). Fine for
light bot deterrence; add a used-token cache if replay matters.
"""
import base64
import hashlib
import hmac
import io
import os
import random
import secrets
import time

from PIL import Image, ImageDraw

_SECRET = os.environ.get("CAPTCHA_SECRET", secrets.token_hex(16)).encode()
_TTL = int(os.environ.get("CAPTCHA_TTL", "300"))
# No ambiguous chars (0/O, 1/I/L).
_ALPHABET = "ABCDEFGHJKMNPQRSTUVWXYZ23456789"


def _sign(answer: str, expiry: int) -> str:
    msg = f"{answer.strip().lower()}|{expiry}".encode()
    return hmac.new(_SECRET, msg, hashlib.sha256).hexdigest()


def _draw(code: str) -> str:
    w, h = 120, 40
    img = Image.new("RGB", (w, h), (240, 244, 248))
    d = ImageDraw.Draw(img)
    for _ in range(6):
        d.line(
            [(random.randint(0, w), random.randint(0, h)),
             (random.randint(0, w), random.randint(0, h))],
            fill=(190, 200, 210), width=1,
        )
    for i, ch in enumerate(code):
        d.text((14 + i * 26, random.randint(8, 18)), ch,
               fill=(random.randint(20, 90), random.randint(20, 90), random.randint(90, 150)))
    buf = io.BytesIO()
    img.save(buf, format="PNG")
    return "data:image/png;base64," + base64.b64encode(buf.getvalue()).decode()


def issue() -> tuple[str, str]:
    """Return (token, data-uri PNG). The plaintext code lives only in the image."""
    code = "".join(random.choice(_ALPHABET) for _ in range(4))
    expiry = int(time.time()) + _TTL
    token = f"{expiry}.{_sign(code, expiry)}"
    return token, _draw(code)


def verify(token: str, answer: str) -> bool:
    if not token or not answer:
        return False
    try:
        expiry_s, sig = token.split(".", 1)
        expiry = int(expiry_s)
    except ValueError:
        return False
    if time.time() > expiry:
        return False
    return hmac.compare_digest(sig, _sign(answer, expiry))


if __name__ == "__main__":
    # Self-check: correct answer passes; wrong/expired/tampered fail.
    import re

    token, image = issue()
    assert re.match(r"^\d+\.[0-9a-f]{64}$", token), token
    assert image.startswith("data:image/png;base64,")

    exp = int(time.time()) + 60
    good = f"{exp}.{_sign('abcd', exp)}"
    assert verify(good, "abcd") is True
    assert verify(good, "ABCD") is True  # case-insensitive
    assert verify(good, "wxyz") is False
    assert verify(good, "") is False
    assert verify("garbage", "abcd") is False
    past = int(time.time()) - 1
    assert verify(f"{past}.{_sign('abcd', past)}", "abcd") is False  # expired
    print("captcha self-check ok")
