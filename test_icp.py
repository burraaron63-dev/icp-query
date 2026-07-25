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
