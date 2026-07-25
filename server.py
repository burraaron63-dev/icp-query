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
