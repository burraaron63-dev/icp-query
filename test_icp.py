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
        "mainLicence": "",
        "serviceLicence": "京ICP备00000001号",
        "domain": "example.com",
        "serviceName": "",
        "natureName": "企业",
        "updateRecordTime": "2024-01-01",
    }


def test_map_row_missing_keys():
    assert icp.map_row({}) == {
        "unitName": "", "mainLicence": "", "serviceLicence": "", "domain": "",
        "serviceName": "", "natureName": "", "updateRecordTime": "",
    }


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
        "unitName": "示例公司", "mainLicence": "", "serviceLicence": "京ICP备1号",
        "domain": "example.com", "serviceName": "", "natureName": "企业", "updateRecordTime": "2024-01-01"}]


def test_query_web_server_error_becomes_icperror():
    payload = {"code": 500}
    with pytest.raises(icp.ICPError):
        icp.query_web("example.com", transport=_mock_transport(payload))


def test_query_web_rejects_unknown_service_type():
    with pytest.raises(icp.ICPError):
        icp.query_web("example.com", service_type=99, transport=_mock_transport({}))


def test_throttle_enforces_interval(monkeypatch):
    import time
    monkeypatch.setattr(icp, "MIN_INTERVAL", 0.2)
    monkeypatch.setattr(icp, "_last_used", {})
    t0 = time.monotonic()
    icp._throttle("p1")   # first call: no wait
    icp._throttle("p1")   # second call on same key: waits ~0.2s
    assert time.monotonic() - t0 >= 0.19
    # a different key is independent (no extra wait beyond its own first call)
    t1 = time.monotonic()
    icp._throttle("p2")
    assert time.monotonic() - t1 < 0.1
