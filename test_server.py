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
