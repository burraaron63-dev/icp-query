"""Compare the two HTTP APIs locally. Never query live records."""

import json
import os
import re
import subprocess
import sys
import time
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
from threading import Thread
from unittest.mock import patch

import httpx
from fastapi.testclient import TestClient

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
import captcha  # noqa: E402
import icp  # noqa: E402
import ratelimit  # noqa: E402
import server  # noqa: E402

SECRET = "local-compatibility-test"
INTERNAL_KEY = "local-internal-key"
API_TOKEN = "local-records-only"
QUERY_TYPES = {"web": 1, "app": 6, "mapp": 7, "kapp": 8}
COMPANY = "示例（北京）科技 & 研发 + 服务有限公司"
LICENCE = "京ICP备00000001号-2"
ROW_FIELDS = {
    "unitName",
    "mainLicence",
    "serviceLicence",
    "domain",
    "serviceName",
    "natureName",
    "updateRecordTime",
}


def records(search, service_type):
    if service_type not in (1, 6, 7, 8):
        raise icp.ICPError("不支持的查询类型")
    if search == "broken":
        raise icp.ICPError("工信部服务器异常")
    if search == "empty":
        return []
    row = {
        "unitName": COMPANY,
        "domain" if service_type == 1 else "serviceName": search,
        "natureName": None,
        "serviceLicence": f"测试号-{service_type}",
        "extra": "ignored",
    }
    if search in (COMPANY, LICENCE):
        row.update(domain="www.example.com", serviceLicence=LICENCE)
    if search != COMPANY:
        return [row]
    return [
        row,
        {
            "unitName": COMPANY,
            "domain": "docs.example.com",
            "serviceLicence": "",
            "serviceName": None,
            "natureName": "企业",
            "updateRecordTime": "2024-01-01 12:00:00",
            "leaderName": "不应返回",
        },
    ]


def lookup(search, service_type):
    return [icp.map_row(row) for row in records(search, service_type)]


class Fixture(BaseHTTPRequestHandler):
    def do_POST(self):
        data = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        assert (data["pageNum"], data["pageSize"]) == (1, 40)
        if self.server.api_format == "typed":
            assert self.path.startswith("/query/")
            kind = QUERY_TYPES[self.path.removeprefix("/query/")]
            assert set(data) == {"search", "pageNum", "pageSize"}
            assert self.headers.get_all("Authorization") == [f"Bearer {API_TOKEN}"]
            term = data["search"]
        else:
            assert self.path == "/icpAbbreviateInfo/queryByCondition"
            assert set(data) == {"unitName", "serviceType", "pageNum", "pageSize"}
            assert "Authorization" not in self.headers
            term, kind = data["unitName"], data["serviceType"]
        headers = {key.lower().replace("_", "-") for key in self.headers}
        assert headers.isdisjoint(
            {
                "cookie",
                "captcha-token",
                "captcha-answer",
                "captcha-secret",
            }
        )
        assert SECRET not in str(self.headers)
        try:
            rows = records(term, kind)
            body = (
                {"code": 200}
                if self.server.api_format == "typed"
                else {"success": True}
            )
            body["params"] = {"list": rows}
        except icp.ICPError:
            body = {"code": 500}
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(json.dumps(body).encode())

    def log_message(self, *args):
        pass


def cases():
    for route in [
        "/",
        "/openapi.json",
        "/docs",
        "/redoc",
        "/docs/oauth2-redirect",
        "/api/query",
        "/api/batch",
        "/missing",
    ]:
        yield "GET", route, {}
    for route in ["/api/verify", "/api/cancel", "/api/query/?x=1"]:
        yield "POST", route, {}
    for name in ["query", "batch"]:
        for body in ["", "null", "{", "[]", "{}", '{"search":1,"searches":[null]}']:
            yield (
                "POST",
                "/api/" + name,
                {"content": body, "headers": {"Content-Type": "application/json"}},
            )
    exp = int(time.time()) + 300
    valid = {
        "captcha_token": f"{exp}.{captcha._sign('abcd', exp)}",
        "captcha_answer": " AbCD ",
    }
    for term in ["", "example.com", "  示例科技  ", "broken", "empty"]:
        yield "POST", "/api/query", {"json": {**valid, "search": term}}
    for kind, term in [
        (1, "  www.example.com  "),
        (1, "示例.测试"),
        (1, COMPANY),
        (1, LICENCE),
        (6, "示例 APP v2.0"),
        (7, "示例小程序·出行"),
        (8, "示例快应用（轻享版）"),
    ]:
        yield (
            "POST",
            "/api/query",
            {
                "json": {**valid, "search": term, "service_type": kind},
                "headers": {
                    "Authorization": "Bearer local-test",
                    "Cookie": "session=test",
                },
            },
        )
    yield (
        "POST",
        "/api/batch",
        {
            "json": {**valid, "searches": [LICENCE, COMPANY, "docs.example.com"]},
        },
    )
    for kind in [1, "6", 7, 8, 99, "x", None]:
        yield (
            "POST",
            "/api/batch",
            {
                "json": {
                    **valid,
                    "searches": [" app ", " ", "empty", "broken", "app"],
                    "service_type": kind,
                }
            },
        )
    for body in [
        {"search": " "},
        {"search": "example.com"},
        {"search": "x", "captcha_token": "bad"},
    ]:
        yield "POST", "/api/query", {"json": body}
    # The beian-site backend calls this one server-to-server with a shared secret.
    for headers in [{}, {"x-internal-key": "wrong"}, {"x-internal-key": INTERNAL_KEY}]:
        for query in ["", "?search=", "?search=%20%20", "?search=example.com",
                      "?search=example.com&service_type=6", "?search=x&service_type=bad",
                      "?search=%E7%A4%BA%E4%BE%8B%E5%B0%8F%E7%A8%8B%E5%BA%8F&service_type=7"]:
            yield "GET", "/internal/query" + query, {"headers": headers}
    for body in [
        {"searches": []},
        {"searches": ["x"]},
        {**valid, "searches": ["x"] * 101, "service_type": 99},
    ]:
        yield "POST", "/api/batch", {"json": body}


def compare(old, new):
    for n, (method, path, kwargs) in enumerate(cases(), 1):
        a = old.request(method, path, **kwargs)
        b = new.request(method, path, **kwargs)
        assert a.status_code == b.status_code, (
            method,
            path,
            a.status_code,
            b.status_code,
        )
        assert a.headers.get("content-type") == b.headers.get("content-type"), path
        if a.is_redirect:
            assert a.headers["location"] == b.headers["location"], path
        elif "application/json" in a.headers.get("content-type", ""):
            actual = b.json()
            assert a.json() == actual, (method, path, a.json(), actual)
            if path.startswith(("/api/query", "/api/batch", "/internal/query")):
                for item in actual.get("results", [actual]):
                    for row in item.get("rows", []):
                        assert row.keys() == ROW_FIELDS, row
                        assert None not in row.values(), row
        else:
            assert a.text.split() == b.text.split(), path
    print(f"{n} HTTP response comparisons passed")


def compare_format(api_format):
    with HTTPServer(("127.0.0.1", 0), Fixture) as fixture:
        fixture.api_format = api_format
        Thread(target=fixture.serve_forever, daemon=True).start()
        env = {
            "ICP_BASE": f"http://127.0.0.1:{fixture.server_port}",
            "CAPTCHA_SECRET": SECRET,
            "RATE_LIMIT": "0",
            "ICP_INTERNAL_KEY": INTERNAL_KEY,
        }
        if api_format == "typed":
            env.update(ICP_API_FORMAT="typed", ICP_API_TOKEN=API_TOKEN)
        executable = Path(
            os.environ.get("ICP_TEST_BINARY", ROOT / "target/release/icp-query")
        )
        proc = subprocess.Popen(
            [executable, "--port", "0"], stderr=subprocess.PIPE, text=True, env=env
        )
        try:
            address = re.search(
                r"http://127\.0\.0\.1:\d+", proc.stderr.readline()
            ).group()
            with (
                patch.object(icp, "query_web", lookup),
                patch.object(captcha, "_SECRET", SECRET.encode()),
                patch.object(ratelimit, "LIMIT", 0),
                patch.object(server, "_INTERNAL_KEY", INTERNAL_KEY),
                TestClient(server.app, base_url=address, follow_redirects=False) as old,
                httpx.Client(base_url=address, trust_env=False) as new,
            ):
                print(api_format, end=" ")
                compare(old, new)
        finally:
            proc.terminate()
            proc.wait(timeout=5)
            fixture.shutdown()


if __name__ == "__main__":
    for api_format in ("condition", "typed"):
        compare_format(api_format)
