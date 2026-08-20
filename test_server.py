import time

import pytest
from fastapi.testclient import TestClient
import captcha
import icp
import ratelimit
import server


client = TestClient(server.app)


@pytest.fixture(autouse=True)
def _reset_rate(monkeypatch):
    """Isolate each test from the shared limiter; generous cap unless a test lowers it."""
    ratelimit._hits.clear()
    monkeypatch.setattr(ratelimit, "LIMIT", 1000)
    yield
    ratelimit._hits.clear()


def _good_captcha(answer="abcd"):
    """Build a valid token for a known answer (stateless HMAC, no image needed)."""
    exp = int(time.time()) + 60
    return {"captcha_token": f"{exp}.{captcha._sign(answer, exp)}", "captcha_answer": answer}


def test_index_served():
    r = client.get("/")
    assert r.status_code == 200
    assert "ICP 备案查询" in r.text


def test_captcha_endpoint():
    r = client.get("/api/captcha")
    body = r.json()
    assert body["image"].startswith("data:image/png;base64,")
    assert "." in body["token"]


def test_query_returns_rows(monkeypatch):
    monkeypatch.setattr(icp, "query_web", lambda s, st=1: [{"unitName": "示例公司"}])
    r = client.post("/api/query", json={"search": "example.com", **_good_captcha()})
    assert r.status_code == 200
    assert r.json() == {"rows": [{"unitName": "示例公司"}]}


def test_query_passes_service_type(monkeypatch):
    seen = {}
    monkeypatch.setattr(icp, "query_web", lambda s, st=1: seen.setdefault("st", st) or [])
    client.post("/api/query", json={"search": "x", "service_type": 6, **_good_captcha()})
    assert seen["st"] == 6


def test_query_bad_captcha(monkeypatch):
    monkeypatch.setattr(icp, "query_web", lambda s, st=1: [{"unitName": "不该被调用"}])
    r = client.post("/api/query", json={"search": "x", "captcha_token": "bad", "captcha_answer": "zz"})
    assert r.json() == {"error": "验证码错误，请重试"}


def test_query_icperror_becomes_error(monkeypatch):
    def boom(s, st=1):
        raise icp.ICPError("工信部服务器异常")
    monkeypatch.setattr(icp, "query_web", boom)
    r = client.post("/api/query", json={"search": "x", **_good_captcha()})
    assert r.json() == {"error": "工信部服务器异常"}


def test_query_empty_search():
    r = client.post("/api/query", json={"search": "   ", **_good_captcha()})
    assert r.json() == {"error": "请输入查询内容"}


def test_batch_query(monkeypatch):
    monkeypatch.setattr(icp, "query_web", lambda s, st=1: [{"unitName": s}])
    r = client.post("/api/batch", json={"searches": ["a.com", "  ", "b.com"], **_good_captcha()})
    assert r.json() == {"results": [
        {"search": "a.com", "rows": [{"unitName": "a.com"}]},
        {"search": "b.com", "rows": [{"unitName": "b.com"}]},
    ]}


def test_batch_bad_captcha():
    r = client.post("/api/batch", json={"searches": ["a.com"], "captcha_token": "bad", "captcha_answer": "zz"})
    assert r.json() == {"error": "验证码错误，请重试"}


def test_rate_limit_429(monkeypatch):
    monkeypatch.setattr(icp, "query_web", lambda s, st=1: [])
    monkeypatch.setattr(ratelimit, "LIMIT", 2)
    body = {"search": "x", **_good_captcha()}
    assert client.post("/api/query", json=body).status_code == 200
    assert client.post("/api/query", json=body).status_code == 200
    r = client.post("/api/query", json=body)
    assert r.status_code == 429
    assert r.json() == {"error": "请求过于频繁，请稍后再试"}
