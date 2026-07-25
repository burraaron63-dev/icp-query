import base64
import io
import numpy as np
from PIL import Image


_ROW_KEYS = ("unitName", "serviceLicence", "domain", "natureName", "updateRecordTime")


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
