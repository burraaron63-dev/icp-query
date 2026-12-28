import base64
import hashlib
import io
import os
import random
import threading
import time
import uuid

import httpx
import numpy as np
from PIL import Image


# APP/小程序/快应用 use serviceName instead of domain; keep both so any type renders.
# mainLicence (主体备案号) added alongside serviceLicence (网站备案号) — both are
# present on the raw MIIT response, downstream consumers expect both separately.
_ROW_KEYS = ("unitName", "mainLicence", "serviceLicence", "domain", "serviceName", "natureName", "updateRecordTime")

# serviceType values accepted by the MIIT query API.
SERVICE_TYPES = {1: "网站", 6: "APP", 7: "小程序", 8: "快应用"}


def map_row(item: dict) -> dict:
    return {k: item.get(k, "") or "" for k in _ROW_KEYS}


def match_slider_offset(small_b64: str, big_b64: str) -> tuple[bool, int]:
    """Locate the square gap in the big image; return (found, x_offset)."""
    small_bytes = base64.b64decode(small_b64)
    big_bytes = base64.b64decode(big_b64)

    with Image.open(io.BytesIO(small_bytes)) as sm:
        sw, sh = sm.size

    big_img = np.asarray(Image.open(io.BytesIO(big_bytes)).convert("RGB"))
    resized = big_img[::2, ::2]
    h, w = resized.shape[:2]
    min_side = max(1, int(min(sw, sh) * 0.25))
    skip_left = sw // 4
    good_enough = (min_side * min_side * 3) // 2

    q = resized.astype(np.int32) & ~3
    color_id = q[:, :, 0] + q[:, :, 1] * 256 + q[:, :, 2] * 65536

    unique, counts = np.unique(color_id.ravel(), return_counts=True)
    top_indices = np.argpartition(counts, max(-3, -len(counts)))[-3:]

    best_area = 0
    best_x = 0
    col_run = np.empty((h, w), dtype=np.int32)

    for idx in top_indices:
        mask = color_id == unique[idx]
        col_run[0] = mask[0]
        for y in range(1, h):
            col_run[y] = (col_run[y - 1] + 1) * mask[y]

        for y in range(min_side, h):
            row = col_run[y]
            x = skip_left
            while x < w:
                if row[x] < min_side:
                    x += 1
                    continue
                s = x
                while x < w and row[x] >= min_side:
                    x += 1
                run_w = x - s
                run_h = int(row[s])
                if run_h > 0:
                    ratio = run_w / run_h
                    area = run_w * run_h
                    if 0.7 < ratio < 1.4 and area > best_area:
                        best_area = area
                        best_x = s
                        if best_area >= good_enough:
                            return True, best_x * 2

    if best_area == 0:
        return False, 0
    return True, best_x * 2


BASE = os.environ.get("ICP_BASE", "https://hlwicpfwc.miit.gov.cn/icpproject_query/api")
TIMEOUT = float(os.environ.get("ICP_TIMEOUT", "30"))
RETRIES = int(os.environ.get("ICP_CAPTCHA_RETRIES", "5"))

# Outbound proxy pool: comma-separated URLs, e.g. "http://1.2.3.4:8080,http://u:p@5.6.7.8:3128".
# One proxy is picked at random per query (a query's captcha sequence must share one IP).
_PROXIES = [p.strip() for p in os.environ.get("ICP_PROXIES", "").split(",") if p.strip()]
# Minimum seconds between upstream calls on the same proxy (0 = off). Throttles scraping to dodge WAF bans.
MIN_INTERVAL = float(os.environ.get("ICP_MIN_INTERVAL", "0"))

_throttle_lock = threading.Lock()
_last_used: dict[str, float] = {}


def _throttle(key: str) -> None:
    """Block until MIN_INTERVAL has elapsed since the last call on this proxy key."""
    if MIN_INTERVAL <= 0:
        return
    with _throttle_lock:  # reserve the slot, then sleep outside the lock so other proxies aren't blocked
        start = max(time.monotonic(), _last_used.get(key, 0.0) + MIN_INTERVAL)
        _last_used[key] = start
    wait = start - time.monotonic()
    if wait > 0:
        time.sleep(wait)

_HEADERS = {
    "User-Agent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 "
                  "(KHTML, like Gecko) Chrome/101.0.4951.41 Safari/537.36 Edg/101.0.1210.32",
    "Origin": "https://beian.miit.gov.cn",
    "Referer": "https://beian.miit.gov.cn/",
    "Accept": "application/json, text/plain, */*",
}


class ICPError(Exception):
    pass


class _Retry(Exception):
    pass


def _client(transport=None, proxy=None) -> httpx.Client:
    headers = dict(_HEADERS)
    headers["Cookie"] = f"__jsluid_s={uuid.uuid4().hex}"
    return httpx.Client(verify=False, timeout=TIMEOUT, headers=headers, transport=transport, proxy=proxy)


def _client_uid() -> str:
    hexs = "0123456789abcdef"
    u = [random.choice(hexs) for _ in range(36)]
    u[14] = "4"
    u[19] = hexs[(3 & int(u[19], 16)) | 8]
    u[8] = u[13] = u[18] = u[23] = "-"
    return "point-" + "".join(u)


def get_token(client: httpx.Client) -> str:
    ts = int(time.time() * 1000)
    auth_key = hashlib.md5(f"testtest{ts}".encode()).hexdigest()
    r = client.post(f"{BASE}/auth", data={"authKey": auth_key, "timeStamp": ts})
    try:
        return r.json()["params"]["bussiness"]
    except Exception:
        raise ICPError("获取令牌失败，请稍后再试")


def solve_captcha(client: httpx.Client, token: str) -> tuple[str, str]:
    h = {"token": token, "Content-Type": "application/json"}
    r = client.post(f"{BASE}/image/getCheckImagePoint", json={"clientUid": _client_uid()}, headers=h)
    p = r.json().get("params") or {}
    uuid_, big, small = p.get("uuid"), p.get("bigImage"), p.get("smallImage")
    if not (uuid_ and big and small):
        raise _Retry()
    ok, offset = match_slider_offset(small, big)
    if not ok:
        raise _Retry()
    r = client.post(f"{BASE}/image/checkImage", json={"key": uuid_, "value": str(offset)}, headers=h)
    d = r.json()
    if not d.get("success"):
        raise _Retry()
    return uuid_, d["params"]


def query_web(search: str, service_type: int = 1, page_num: int = 1, page_size: int = 40, transport=None) -> list[dict]:
    if service_type not in SERVICE_TYPES:
        raise ICPError("不支持的查询类型")
    proxy = random.choice(_PROXIES) if _PROXIES else None
    _throttle(proxy or "direct")
    with _client(transport=transport, proxy=proxy) as client:
        token = get_token(client)
        last = None
        for _ in range(RETRIES):
            try:
                uuid_, sign = solve_captcha(client, token)
            except _Retry:
                continue
            h = {"token": token, "uuid": uuid_, "sign": sign, "Content-Type": "application/json"}
            body = {"pageNum": page_num, "pageSize": page_size, "unitName": search, "serviceType": service_type}
            r = client.post(f"{BASE}/icpAbbreviateInfo/queryByCondition", json=body, headers=h)
            if "当前访问疑似黑客攻击" in r.text:
                raise ICPError("访问被拦截，请稍后再试")
            data = r.json()
            if data.get("code") == 500:
                raise ICPError("工信部服务器异常")
            if not data.get("success", True):
                last = data.get("msg") or "查询失败"
                continue
            items = (data.get("params") or {}).get("list") or []
            return [map_row(i) for i in items]
        raise ICPError(last or "验证码识别失败，请重试")
