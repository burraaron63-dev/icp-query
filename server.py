from pathlib import Path
from fastapi import FastAPI
from fastapi.responses import HTMLResponse, JSONResponse
from pydantic import BaseModel
import captcha
import icp

app = FastAPI()
_INDEX = Path(__file__).parent / "index.html"


class Query(BaseModel):
    search: str
    service_type: int = 1
    captcha_token: str = ""
    captcha_answer: str = ""


class BatchQuery(BaseModel):
    searches: list[str]
    service_type: int = 1
    captcha_token: str = ""
    captcha_answer: str = ""


@app.get("/", response_class=HTMLResponse)
def index():
    return _INDEX.read_text(encoding="utf-8")


@app.get("/api/captcha")
def get_captcha():
    token, image = captcha.issue()
    return {"token": token, "image": image}


def _query_one(search: str, service_type: int) -> dict:
    try:
        return {"rows": icp.query_web(search, service_type)}
    except icp.ICPError as e:
        return {"error": str(e)}
    except Exception:
        return {"error": "查询失败，请稍后再试"}


@app.post("/api/query")
def query(q: Query):
    search = q.search.strip()
    if not search:
        return JSONResponse({"error": "请输入查询内容"})
    if not captcha.verify(q.captcha_token, q.captcha_answer):
        return JSONResponse({"error": "验证码错误，请重试"})
    return JSONResponse(_query_one(search, q.service_type))


@app.post("/api/batch")
def batch(q: BatchQuery):
    searches = [s.strip() for s in q.searches if s.strip()]
    if not searches:
        return JSONResponse({"error": "请输入查询内容"})
    if not captcha.verify(q.captcha_token, q.captcha_answer):
        return JSONResponse({"error": "验证码错误，请重试"})
    results = [{"search": s, **_query_one(s, q.service_type)} for s in searches]
    return {"results": results}
