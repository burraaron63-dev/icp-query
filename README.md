| `server.py` | FastAPI：`GET /` 页面、`GET /api/captcha`、`POST /api/query`、`POST /api/batch`、`GET /internal/query` |# ICP Query · ICP 备案查询

> 本页记录原 Python 版本。[Rust 版本](RUST.md) 可单文件启动，已自行实现上游鉴权与滑块识别，功能与本页等价，无需 Python 运行时。

一个自包含的 ICP 备案查询网页小工具：输入域名或单位名称，直接查询工信部官方接口并返回备案信息。
支持网站、APP、小程序、快应用四类查询，以及批量查询。工信部滑块验证码在本地用纯 NumPy + Pillow 解决，无需 ML 模型。

**Demo（UI 参考）：** <https://www.beianyuantou.com/icp-query> — 本项目界面与交互参考该站点。

## 界面预览

下图为界面参考的 beianyuantou 站点（本项目 UI 以此为蓝本，页面更精简）。注意：工信部滑块验证码在服务端自动完成；前端表单另带一个本站图形验证码用于防刷，与工信部验证码无关：

![界面参考](docs/web.png)

## 功能

- 按域名 / 单位名称查询**网站、APP、小程序、快应用**四类备案（`serviceType` = 1 / 6 / 7 / 8）
- **批量查询**：一次提交多个域名 / 单位名称（换行、逗号或空格分隔），逐条返回结果
- 直连工信部官方接口 `hlwicpfwc.miit.gov.cn`，返回真实数据
- 本地破解工信部滑块验证码（纯图像算法，无 ONNX / OpenCV / 打码平台依赖）
- 前端表单自带**图形验证码**防刷（无状态 HMAC token，服务端校验，无需 session 存储）
- **入站限流**：按客户端 IP 滑动窗口限制 `/api/query`、`/api/batch` 请求频率，超限返回 429
- **出站代理池**：对工信部的请求可轮换代理 IP，并按代理限速，降低触发 WAF 封禁概率
- 验证码失败自动重试；自动携带 `__jsluid_s` Cookie 规避 WAF
- 一个页面 + 若干 API，零构建、零前端框架

## 安装

```bash
pip install -r requirements.txt
```

依赖：`fastapi`、`uvicorn`、`httpx`、`numpy`、`Pillow`、`pytest`。

## 运行

```bash
uvicorn server:app --port 8000
```

然后在浏览器打开 <http://127.0.0.1:8000>，输入域名（如 `qq.com`）查询。

## Docker 部署

```bash
# 方式一：docker compose（推荐，环境变量在 docker-compose.yml 里放开注释即可）
docker compose up -d

# 方式二：手动构建运行
docker build -t icp-query .
docker run -d -p 8000:8000 --name icp-query \
  -e RATE_LIMIT=10 -e ICP_MIN_INTERVAL=1 \
  icp-query
```

镜像基于 `python:3.11-slim`，内置 `HEALTHCHECK`（探测 `GET /`）。容器内 uvicorn 以 `--host 0.0.0.0` 监听 8000。所有[环境变量](#环境变量)均可通过 `-e` 或 compose 的 `environment` 注入。

## API

所有查询接口都需要图形验证码。先取验证码，再带 `captcha_token` + `captcha_answer` 提交查询。

#### `GET /api/captcha` 取图形验证码

返回 `{"token": "...", "image": "data:image/png;base64,..."}`。`token` 随查询回传，`image` 直接用于 `<img src>`。

#### `POST /api/query` 单条查询

请求体：

| 字段 | 必填 | 默认 | 说明 |
|------|------|------|------|
| `search` | 是 | — | 域名或单位名称 |
| `service_type` | 否 | `1` | 查询类型：`1` 网站 / `6` APP / `7` 小程序 / `8` 快应用 |
| `captcha_token` | 是 | — | `GET /api/captcha` 返回的 token |
| `captcha_answer` | 是 | — | 用户填写的验证码（大小写不敏感） |

```bash
CAP=$(curl -s http://127.0.0.1:8000/api/captcha)   # 取 token 与图片，人工识别图片后填 answer
curl -s -X POST http://127.0.0.1:8000/api/query \
  -H "Content-Type: application/json" \
  -d '{"search": "baidu.com", "service_type": 1, "captcha_token": "...", "captcha_answer": "AB3D"}'
```

成功返回 `{"rows": [...]}`，失败返回 `{"error": "友好提示"}`（含验证码错误）。

```json
{
  "rows": [
    {
      "unitName": "北京百度网讯科技有限公司",
      "mainLicence": "京ICP证030173号",
      "serviceLicence": "京ICP证030173号-1",
      "domain": "baidu.com",
      "serviceName": "",
      "natureName": "企业",
      "updateRecordTime": "2019-05-16 16:06:21"
    }
  ]
}
```

#### `POST /api/batch` 批量查询

请求体把 `search` 换成 `searches`（字符串数组），其余字段同上；一次验证码覆盖整批：

```bash
curl -s -X POST http://127.0.0.1:8000/api/batch \
  -H "Content-Type: application/json" \
  -d '{"searches": ["baidu.com", "qq.com"], "service_type": 1, "captcha_token": "...", "captcha_answer": "AB3D"}'
```

返回 `{"results": [{"search": "baidu.com", "rows": [...]}, {"search": "qq.com", "error": "..."}]}`，逐条给出结果或错误。

#### `GET /internal/query` 服务端内部查询

给自有后端做服务器间调用，用 `x-internal-key` 头共享密钥鉴权，**不需要图形验证码、也不受按 IP 限流约束**——调用方是自己的后端，不是匿名浏览器，限流与验证码由调用方在其公开页面上自行实施。密钥未配置或不匹配时返回 HTTP 401。

```bash
curl -s -H "x-internal-key: $ICP_INTERNAL_KEY" \
  "http://127.0.0.1:8000/internal/query?search=baidu.com&service_type=1"
```

查询参数：`search`（必填）、`service_type`（可选，默认 `1`）。成功返回 `{"rows": [...]}`，与 `/api/query` 字段一致。

### 返回字段

| 字段 | 含义 |
|------|------|
| `unitName` | 单位名称 |
| `mainLicence` | 主体备案号 |
| `serviceLicence` | 网站/服务备案号 |
| `domain` | 域名（网站类） |
| `serviceName` | 服务名称（APP / 小程序 / 快应用类） |
| `natureName` | 单位性质（企业 / 个人 等） |
| `updateRecordTime` | 审核通过时间 |

## 环境变量

| 变量 | 默认值 | 说明 |
|------|--------|------|
| `ICP_BASE` | `https://hlwicpfwc.miit.gov.cn/icpproject_query/api` | 工信部备案查询 API 基础 URL |
| `ICP_TIMEOUT` | `30` | 单次请求超时时间（秒） |
| `ICP_CAPTCHA_RETRIES` | `5` | 滑块验证失败重试次数 |
| `ICP_INTERNAL_KEY` | 空 | `/internal/query` 的共享密钥；留空则该接口一律返回 401 |
| `CAPTCHA_SECRET` | 每次启动随机 | 图形验证码 HMAC 密钥；设固定值可让 token 跨重启有效 |
| `CAPTCHA_TTL` | `300` | 图形验证码有效期（秒） |
| `RATE_LIMIT` | `10` | 每个 IP 在 `RATE_WINDOW` 内的最大查询次数；`≤0` 关闭限流 |
| `RATE_WINDOW` | `60` | 入站限流滑动窗口（秒） |
| `ICP_PROXIES` | 空 | 出站代理池，逗号分隔，如 `http://1.2.3.4:8080,http://u:p@5.6.7.8:3128`；每次查询随机选一个 |
| `ICP_MIN_INTERVAL` | `0` | 同一代理两次工信部请求的最小间隔（秒），`0` 关闭；配合代理池限速防封 |

## 工作原理

`icp.py` 复刻工信部官方查询链路：

1. **鉴权** — `authKey = md5("testtest" + 时间戳)`，POST `/auth` 换取 token
2. **取验证码** — `/image/getCheckImagePoint` 返回背景大图 + 滑块小图
3. **解滑块** — `match_slider_offset()` 用颜色量化 + 游程扫描定位缺口 x 偏移（纯 NumPy）
4. **校验** — `/image/checkImage` 提交偏移量，换取 `sign`
5. **查询** — 带 `token/uuid/sign` 请求 `/icpAbbreviateInfo/queryByCondition`，映射结果

第 2–4 步在重试循环中执行，验证码识别失败自动重取重试。

## 项目结构

| 文件 | 职责 |
|------|------|
| `icp.py` | 工信部接口客户端：鉴权、滑块识别、查询、字段映射 |
| `captcha.py` | 前端图形验证码：无状态 HMAC 签发 / 校验，Pillow 生成图片 |
| `ratelimit.py` | 入站限流：按 IP 的滑动窗口频率限制 |
| `server.py` | FastAPI：`GET /` 页面、`GET /api/captcha`、`POST /api/query`、`POST /api/batch` |
| `index.html` | 纯 HTML/CSS/JS 单页，无框架无构建 |
| `test_icp.py` / `test_server.py` | 单元测试（滑块算法、字段映射、完整流程、API 错误处理） |

## 测试

```bash
pytest
```

滑块算法与查询流程用合成图片和 `httpx.MockTransport` 离线测试，无需联网。

## 范围与合规

- 支持网站 / APP / 小程序 / 快应用四类查询及批量查询；内置出站代理池与入站限流，不含分布式抓取
- 仅访问**公开**的工信部备案查询接口（与上述 Demo 站点同一入口）
- 批量查询逐条串行、速度较慢，**请以人工节奏使用、勿滥用**；请遵守工信部服务条款与当地法律法规

## 致谢

核心查询流程与滑块算法参考开源项目 [HG-ha/ICP_Query](https://github.com/HG-ha/ICP_Query)。
