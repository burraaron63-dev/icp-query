# ICP 查询网页小工具 Implementation Plan

> **历史文档，已被取代。** 本文是 2026-07-25 的初版实施计划，描述的是
> Python / FastAPI 实现：`browser → index.html → server.py → icp.py`，技术栈为
> Python 3.10+、FastAPI、uvicorn、httpx、numpy、Pillow、pytest。该实现已于
> 2026-12-28 用 Rust 重写，Python 代码与依赖均已删除，文中的技术栈、文件布局
> 以及「仅网站查询、无 APP / 小程序 / 快应用、无批量、无代理池」等约束都不再
> 成立——这些能力后来都已实现。
>
> 当前实现、接口与部署方式请以 [README](../../../README.md) 为准。此处保留仅为
> 记录当时的设计取舍；其中的查询链路（鉴权 → 滑块 → 查询）与滑块算法思路仍然
> 适用，Rust 版即据此移植。

> **For agentic workers:** REQUIRED SUB-SKILL: superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A self-contained web tool that queries the official MIIT ICP filing system for a domain/unit name and shows the 网站备案 records in a beianyuantou-style table.

**Architecture:** `browser → index.html → server.py (FastAPI) → icp.py (MIIT client) → hlwicpfwc.miit.gov.cn`. `icp.py` ports HG-ha/ICP_Query's core (auth → slider-captcha → query); the slider is solved with pure numpy/Pillow (no ML). `server.py` is a thin FastAPI layer serving the page and one JSON endpoint.

**Tech Stack:** Python 3.10+, FastAPI, uvicorn, httpx, numpy, Pillow, pytest.

## Global Constraints

- Query type is **web only** (`serviceType = 1`). No APP/小程序/快应用, no batch, no proxy pool.
- MIIT base URL: `https://hlwicpfwc.miit.gov.cn/icpproject_query/api`, overridable via env `ICP_BASE`.
- Env config with defaults: `ICP_TIMEOUT=30` (seconds, float), `ICP_CAPTCHA_RETRIES=5` (int).
- TLS: `httpx.Client(verify=False)` — the government site has a broken cert chain.
- Common headers on every MIIT request: `User-Agent: Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/101.0.4951.41 Safari/537.36 Edg/101.0.1210.32`, `Origin: https://beian.miit.gov.cn`, `Referer: https://beian.miit.gov.cn/`, `Accept: application/json, text/plain, */*`.
- Auth constant is literally `"testtest"` — `authKey = md5("testtest" + timeStamp)`.
- All Python files live at repo root; tests in `test_icp.py` and `test_server.py` at repo root.
- User-facing error strings are Chinese and friendly (never a stack trace).

---

### Task 1: Project scaffolding

**Files:**
- Create: `requirements.txt`
- Modify: `.gitignore`

- [ ] **Step 1: Write `requirements.txt`**

```
fastapi
uvicorn
httpx
numpy
Pillow
pytest
```

- [ ] **Step 2: Ensure `.gitignore` covers Python artifacts** — append if missing:

```
__pycache__/
*.pyc
.venv/
venv/
```

- [ ] **Step 3: Create venv and install**

Run: `python3 -m venv .venv && .venv/bin/pip install -r requirements.txt`
Expected: installs without error.

- [ ] **Step 4: Commit**

```bash
git add requirements.txt .gitignore
git commit -m "chore: project deps and gitignore"
```

---

### Task 2: Slider-captcha solver

**Files:**
- Create: `icp.py`
- Test: `test_icp.py`

**Interfaces:**
- Produces: `match_slider_offset(small_b64: str, big_b64: str) -> tuple[bool, int]` — returns `(True, x_offset)` when the gap is found, `(False, 0)` otherwise. `small_b64`/`big_b64` are base64-encoded PNG/JPEG (no data-URI prefix).

- [ ] **Step 1: Write failing test** — a synthetic big image with a known square gap, `test_icp.py`:

```python
import base64, io
from PIL import Image
import icp


def _b64(img: Image.Image) -> str:
    buf = io.BytesIO()
    img.save(buf, format="PNG")
    return base64.b64encode(buf.getvalue()).decode()


def _make_pair(gap_x=200, gap_size=40):
    big = Image.new("RGB", (400, 200), (100, 150, 200))
    for y in range(80, 80 + gap_size):
        for x in range(gap_x, gap_x + gap_size):
            big.putpixel((x, y), (50, 50, 50))
    small = Image.new("RGB", (gap_size, gap_size), (50, 50, 50))
    return _b64(small), _b64(big)


def test_match_slider_offset_finds_gap():
    small_b64, big_b64 = _make_pair(gap_x=200)
    ok, offset = icp.match_slider_offset(small_b64, big_b64)
    assert ok is True
    assert abs(offset - 200) <= 6


def test_match_slider_offset_no_gap():
    small = Image.new("RGB", (40, 40), (50, 50, 50))
    big = Image.new("RGB", (400, 200), (100, 150, 200))
    buf = io.BytesIO(); big.save(buf, format="PNG")
    sbuf = io.BytesIO(); small.save(sbuf, format="PNG")
    ok, _ = icp.match_slider_offset(
        base64.b64encode(sbuf.getvalue()).decode(),
        base64.b64encode(buf.getvalue()).decode(),
    )
    assert ok is False
```

- [ ] **Step 2: Run test, verify it fails**

Run: `.venv/bin/pytest test_icp.py -v`
Expected: FAIL — `AttributeError: module 'icp' has no attribute 'match_slider_offset'`

- [ ] **Step 3: Write `icp.py` with the solver** (ported verbatim in behavior from HG-ha `ymicp.py`):

```python
import base64
import io
import numpy as np
from PIL import Image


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
```

- [ ] **Step 4: Run test, verify it passes**

Run: `.venv/bin/pytest test_icp.py -v`
Expected: PASS (both tests)

- [ ] **Step 5: Commit**

```bash
git add icp.py test_icp.py
git commit -m "feat: slider-captcha offset solver"
```

---

### Task 3: Field mapper

**Files:**
- Modify: `icp.py`
- Test: `test_icp.py`

**Interfaces:**
- Produces: `map_row(item: dict) -> dict` with keys `unitName, serviceLicence, domain, natureName, updateRecordTime` (missing source keys → `""`).

- [ ] **Step 1: Write failing test** — append to `test_icp.py`:

```python
def test_map_row():
    item = {
        "unitName": "示例科技有限公司",
        "serviceLicence": "京ICP备00000001号",
        "domain": "example.com",
        "natureName": "企业",
        "updateRecordTime": "2024-01-01",
        "leaderName": "忽略我",
    }
    assert icp.map_row(item) == {
        "unitName": "示例科技有限公司",
        "serviceLicence": "京ICP备00000001号",
        "domain": "example.com",
        "natureName": "企业",
        "updateRecordTime": "2024-01-01",
    }


def test_map_row_missing_keys():
    assert icp.map_row({}) == {
        "unitName": "", "serviceLicence": "", "domain": "",
        "natureName": "", "updateRecordTime": "",
    }
```

- [ ] **Step 2: Run test, verify it fails**

Run: `.venv/bin/pytest test_icp.py -k map_row -v`
Expected: FAIL — `AttributeError: module 'icp' has no attribute 'map_row'`

- [ ] **Step 3: Add `map_row` to `icp.py`**

```python
_ROW_KEYS = ("unitName", "serviceLicence", "domain", "natureName", "updateRecordTime")


def map_row(item: dict) -> dict:
    return {k: item.get(k, "") or "" for k in _ROW_KEYS}
```

- [ ] **Step 4: Run test, verify it passes**

Run: `.venv/bin/pytest test_icp.py -k map_row -v`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add icp.py test_icp.py
git commit -m "feat: web-record field mapper"
```

---

### Task 4: MIIT query flow (auth → captcha → query)

**Files:**
- Modify: `icp.py`
- Test: `test_icp.py`

**Interfaces:**
- Consumes: `match_slider_offset`, `map_row` (Tasks 2–3).
- Produces:
  - `class ICPError(Exception)` — carries a friendly Chinese message.
  - `get_token(client: httpx.Client) -> str`
  - `solve_captcha(client: httpx.Client, token: str) -> tuple[str, str]` — returns `(uuid, sign)`; raises `_Retry` on a solvable-but-failed captcha.
  - `query_web(search: str, page_num: int = 1, page_size: int = 40, transport=None) -> list[dict]` — returns mapped rows; raises `ICPError` on terminal failure. `transport` is for tests only.

- [ ] **Step 1: Write failing test** — a full offline flow via `httpx.MockTransport`, append to `test_icp.py`:

```python
import httpx
import pytest


def _mock_transport(query_payload):
    small_b64, big_b64 = _make_pair(gap_x=200)

    def handler(request: httpx.Request) -> httpx.Response:
        url = str(request.url)
        if url.endswith("/auth"):
            return httpx.Response(200, json={"params": {"bussiness": "TOKEN", "expire": 0}})
        if url.endswith("/image/getCheckImagePoint"):
            return httpx.Response(200, json={"params": {
                "uuid": "U1", "bigImage": big_b64, "smallImage": small_b64}})
        if url.endswith("/image/checkImage"):
            return httpx.Response(200, json={"success": True, "params": "SIGN"})
        if url.endswith("/icpAbbreviateInfo/queryByCondition"):
            return httpx.Response(200, json=query_payload)
        return httpx.Response(404)

    return httpx.MockTransport(handler)


def test_query_web_happy_path():
    payload = {"success": True, "params": {"list": [
        {"unitName": "示例公司", "serviceLicence": "京ICP备1号",
         "domain": "example.com", "natureName": "企业", "updateRecordTime": "2024-01-01"}]}}
    rows = icp.query_web("example.com", transport=_mock_transport(payload))
    assert rows == [{
        "unitName": "示例公司", "serviceLicence": "京ICP备1号",
        "domain": "example.com", "natureName": "企业", "updateRecordTime": "2024-01-01"}]


def test_query_web_server_error_becomes_icperror():
    payload = {"code": 500}
    with pytest.raises(icp.ICPError):
        icp.query_web("example.com", transport=_mock_transport(payload))
```

- [ ] **Step 2: Run test, verify it fails**

Run: `.venv/bin/pytest test_icp.py -k query_web -v`
Expected: FAIL — `AttributeError: module 'icp' has no attribute 'query_web'`

- [ ] **Step 3: Add the flow to `icp.py`** — add imports `import hashlib, os, random, time, httpx` at the top, then:

```python
BASE = os.environ.get("ICP_BASE", "https://hlwicpfwc.miit.gov.cn/icpproject_query/api")
TIMEOUT = float(os.environ.get("ICP_TIMEOUT", "30"))
RETRIES = int(os.environ.get("ICP_CAPTCHA_RETRIES", "5"))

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


def _client(transport=None) -> httpx.Client:
    return httpx.Client(verify=False, timeout=TIMEOUT, headers=dict(_HEADERS), transport=transport)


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


def query_web(search: str, page_num: int = 1, page_size: int = 40, transport=None) -> list[dict]:
    with _client(transport=transport) as client:
        token = get_token(client)
        last = None
        for _ in range(RETRIES):
            try:
                uuid_, sign = solve_captcha(client, token)
            except _Retry:
                continue
            h = {"token": token, "uuid": uuid_, "sign": sign, "Content-Type": "application/json"}
            body = {"pageNum": page_num, "pageSize": page_size, "unitName": search, "serviceType": 1}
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
```

- [ ] **Step 4: Run test, verify it passes**

Run: `.venv/bin/pytest test_icp.py -v`
Expected: PASS (all tests)

- [ ] **Step 5: Commit**

```bash
git add icp.py test_icp.py
git commit -m "feat: MIIT auth, captcha solve, and web query flow"
```

---

### Task 5: Frontend page

**Files:**
- Create: `index.html`

**Interfaces:**
- Consumes: `POST /api/query {search}` → `{rows: [...]}` or `{error}` (Task 6 serves it; the page is static and testable by opening, but the fetch needs the server running).

- [ ] **Step 1: Write `index.html`** — vanilla, beianyuantou-style:

```html
<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>ICP 备案查询</title>
<style>
  :root { --fg:#1f2937; --muted:#6b7280; --line:#e5e7eb; --brand:#2563eb; }
  * { box-sizing: border-box; }
  body { margin:0; font-family: -apple-system, "PingFang SC", "Microsoft YaHei", sans-serif;
         color: var(--fg); background:#f8fafc; }
  .wrap { max-width: 860px; margin: 0 auto; padding: 48px 16px; }
  h1 { text-align:center; font-size: 28px; margin: 0 0 24px; }
  .search { display:flex; gap:8px; margin: 0 auto 24px; max-width: 640px; }
  .search input { flex:1; padding:12px 14px; border:1px solid var(--line); border-radius:8px; font-size:15px; }
  .search button { padding:12px 22px; border:0; border-radius:8px; background:var(--brand); color:#fff; font-size:15px; cursor:pointer; }
  .search button:disabled { opacity:.6; cursor:default; }
  .msg { text-align:center; color:var(--muted); padding:24px 0; }
  table { width:100%; border-collapse:collapse; background:#fff; border:1px solid var(--line); border-radius:8px; overflow:hidden; }
  th, td { padding:10px 12px; border-bottom:1px solid var(--line); font-size:14px; text-align:left; }
  th { background:#f1f5f9; color:var(--muted); font-weight:600; }
  tr:last-child td { border-bottom:0; }
</style>
</head>
<body>
<div class="wrap">
  <h1>ICP 备案查询</h1>
  <form class="search" id="form">
    <input id="q" placeholder="输入域名或单位名称，如 example.com" autocomplete="off">
    <button id="btn" type="submit">查询</button>
  </form>
  <div id="out"></div>
</div>
<script>
const form = document.getElementById('form');
const q = document.getElementById('q');
const btn = document.getElementById('btn');
const out = document.getElementById('out');
const COLS = [["unitName","单位名称"],["serviceLicence","备案许可号"],["domain","域名"],["natureName","单位性质"],["updateRecordTime","审核日期"]];

function render(rows) {
  if (!rows.length) { out.innerHTML = '<div class="msg">未查询到备案信息</div>'; return; }
  const head = COLS.map(c => `<th>${c[1]}</th>`).join('');
  const body = rows.map(r => '<tr>' + COLS.map(c => `<td>${(r[c[0]]||'').replace(/</g,'&lt;')}</td>`).join('') + '</tr>').join('');
  out.innerHTML = `<table><thead><tr>${head}</tr></thead><tbody>${body}</tbody></table>`;
}

form.addEventListener('submit', async (e) => {
  e.preventDefault();
  const search = q.value.trim();
  if (!search) return;
  btn.disabled = true;
  out.innerHTML = '<div class="msg">查询中…</div>';
  try {
    const res = await fetch('/api/query', {
      method:'POST', headers:{'Content-Type':'application/json'},
      body: JSON.stringify({ search })
    });
    const data = await res.json();
    if (data.error) { out.innerHTML = `<div class="msg">${data.error}</div>`; }
    else { render(data.rows || []); }
  } catch (_) {
    out.innerHTML = '<div class="msg">请求失败，请稍后再试</div>';
  } finally {
    btn.disabled = false;
  }
});
</script>
</body>
</html>
```

- [ ] **Step 2: Sanity check the file opens** — `open index.html` in a browser; confirm the search box and title render (the fetch will 404 until Task 6, that's expected).

- [ ] **Step 3: Commit**

```bash
git add index.html
git commit -m "feat: beianyuantou-style frontend page"
```

---

### Task 6: FastAPI server

**Files:**
- Create: `server.py`
- Test: `test_server.py`

**Interfaces:**
- Consumes: `icp.query_web`, `icp.ICPError` (Task 4); `index.html` (Task 5).
- Produces: `app` (FastAPI); `GET /` → HTML; `POST /api/query {search}` → `{rows}` or `{error}`.

- [ ] **Step 1: Write failing test** — `test_server.py`:

```python
from fastapi.testclient import TestClient
import icp
import server


client = TestClient(server.app)


def test_index_served():
    r = client.get("/")
    assert r.status_code == 200
    assert "ICP 备案查询" in r.text


def test_query_returns_rows(monkeypatch):
    monkeypatch.setattr(icp, "query_web", lambda s: [{"unitName": "示例公司"}])
    r = client.post("/api/query", json={"search": "example.com"})
    assert r.status_code == 200
    assert r.json() == {"rows": [{"unitName": "示例公司"}]}


def test_query_icperror_becomes_error(monkeypatch):
    def boom(s):
        raise icp.ICPError("工信部服务器异常")
    monkeypatch.setattr(icp, "query_web", boom)
    r = client.post("/api/query", json={"search": "x"})
    assert r.json() == {"error": "工信部服务器异常"}


def test_query_empty_search():
    r = client.post("/api/query", json={"search": "   "})
    assert r.json() == {"error": "请输入查询内容"}
```

- [ ] **Step 2: Run test, verify it fails**

Run: `.venv/bin/pytest test_server.py -v`
Expected: FAIL — `ModuleNotFoundError: No module named 'server'`

- [ ] **Step 3: Write `server.py`**

```python
from pathlib import Path
from fastapi import FastAPI
from fastapi.responses import HTMLResponse, JSONResponse
from pydantic import BaseModel
import icp

app = FastAPI()
_INDEX = Path(__file__).parent / "index.html"


class Query(BaseModel):
    search: str


@app.get("/", response_class=HTMLResponse)
def index():
    return _INDEX.read_text(encoding="utf-8")


@app.post("/api/query")
def query(q: Query):
    search = q.search.strip()
    if not search:
        return JSONResponse({"error": "请输入查询内容"})
    try:
        return {"rows": icp.query_web(search)}
    except icp.ICPError as e:
        return JSONResponse({"error": str(e)})
    except Exception:
        return JSONResponse({"error": "查询失败，请稍后再试"})
```

Note: the endpoint calls `icp.query_web` (module attribute) so `monkeypatch.setattr(icp, "query_web", ...)` works.

- [ ] **Step 4: Run test, verify it passes**

Run: `.venv/bin/pytest test_server.py -v`
Expected: PASS (all four)

- [ ] **Step 5: Full suite + manual smoke**

Run: `.venv/bin/pytest -v` (all pass), then `.venv/bin/uvicorn server:app --port 8000` and open `http://127.0.0.1:8000`, query a real domain (e.g. `qq.com`) to confirm live results.

- [ ] **Step 6: Commit**

```bash
git add server.py test_server.py
git commit -m "feat: FastAPI server serving page and query endpoint"
```

---

### Task 7: README

**Files:**
- Create: `README.md`

- [ ] **Step 1: Write `README.md`** with: one-line description, `pip install -r requirements.txt`, run command `uvicorn server:app --port 8000`, env vars (`ICP_BASE`, `ICP_TIMEOUT`, `ICP_CAPTCHA_RETRIES`), the web-only scope, and a note that it queries the public MIIT备案 lookup at human pace.

- [ ] **Step 2: Commit**

```bash
git add README.md
git commit -m "docs: usage README"
```

---

## Self-Review

**Spec coverage:** auth (T4) · getCheckImagePoint+slider+checkImage (T2,T4) · queryByCondition+mapping (T3,T4) · retry loop (T4) · FastAPI serve+endpoint (T6) · frontend (T5) · error handling 500/拦截/识别失败/网络 (T4,T6) · deps (T1) · tests (T2,T3,T4,T6). All spec sections mapped.

**Placeholder scan:** No TBD/TODO; every step has complete code or an exact command.

**Type consistency:** `match_slider_offset`→`(bool,int)` used by `solve_captcha`; `map_row` keys match frontend `COLS` and `test_map_row`; `query_web(search, ..., transport)` signature matches both the MockTransport test and `server.py`'s `icp.query_web(search)` call; `ICPError` raised in T4, caught in T6. Consistent.
