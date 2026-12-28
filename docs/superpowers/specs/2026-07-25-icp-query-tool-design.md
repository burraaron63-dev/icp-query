# ICP 查询网页小工具 — 设计文档

> **历史文档，已被取代。** 本文是 2026-07-25 的初版设计文档，对应 Python /
> FastAPI 实现（滑块识别用 numpy + Pillow）。该实现已于 2026-12-28 用 Rust 重写
> 并删除 Python 代码；文中「不做：APP / 小程序 / 快应用查询、批量查询、代理池」
> 一节已经过时，这些能力均已实现。
>
> 当前实现与接口请以 [README](../../../README.md) 为准。本文记录的关键发现——
> 滑块可用纯图像算法定位缺口、`checkImage` 请求体为明文无 AES——至今仍然成立，
> 是整个实现得以自包含的前提。

日期：2026-07-25

## 目标

一个 ICP 备案查询的网页小工具。UI 参考 https://www.beianyuantou.com/icp-query 。
仅查询**网页/域名**类备案。**自己实现完整查询链路，不依赖任何上游服务**。
实现参考开源项目 HG-ha/ICP_Query、imxw/icp-query-go（核心流程与滑块算法已核对其源码）。

不做：APP / 小程序 / 快应用查询、批量查询、导出、代理池 / IPv6 轮换。留待后续按需加。

## 关键发现（已核对源码）

- 官方接口 `hlwicpfwc.miit.gov.cn/icpproject_query/api/*`，当前验证码是**滑块**（不是点选）。
- 滑块可用**纯 numpy + Pillow**（约 60 行）定位缺口 x 偏移，**无需 ML 模型 / ONNX / ddddocr / OpenCV**。
- `checkImage` 请求体是明文 `{"key": uuid, "value": offset}`，**无 AES 加密**；成功后返回 `sign`。
- 因此依赖极轻，真正自包含。

## 查询链路（web，serviceType=1）

1. **鉴权** `POST /api/auth`（form）：`authKey = md5("testtest" + timeStamp)`，body `{authKey, timeStamp}` → `params.bussiness` = token，`params.expire`。token 缓存到过期。
2. **取验证码** `POST /api/image/getCheckImagePoint`，header 带 `token`，body `{"clientUid": "point-<uuid4>"}` → `params.{uuid, bigImage, smallImage}`（base64）。
3. **解滑块** `match_slider_offset(small, big)` → 缺口 x 偏移（纯 numpy）。
4. **校验** `POST /api/image/checkImage`，body `{"key": uuid, "value": str(offset)}` → `success` 且 `params` = sign。
5. **查询** `POST /api/icpAbbreviateInfo/queryByCondition`，header 带 `token/uuid/sign`，body `{pageNum, pageSize, unitName, serviceType:1}` → `params.list`。

第 2–4 步放进**重试循环**（默认 5 次）：滑块可能识别失败，失败则重取验证码重试。

公共请求头需包含 `User-Agent`、`Origin/Referer: https://beian.miit.gov.cn`、`Accept: application/json`、`Cookie: __jsluid_s=<32位随机hex>`。TLS 需 `verify=False`（政府站证书链问题）。

## 架构

```
浏览器 ──> index.html ──POST /api/query {search}──> server.py ──> icp.py ──> MIIT 官方 API
```

## 组件（三个文件，各司一职）

### icp.py — MIIT 客户端
纯逻辑，不依赖 web 层，可独立单测。职责：
- `get_token()`：鉴权 + token 缓存
- `match_slider_offset(small_b64, big_b64) -> int`：滑块缺口定位（纯 numpy，端口自 ymicp.py）
- `solve_captcha()`：步骤 2–4，带重试，返回 `(uuid, token, sign)`
- `query_web(name, page_num=1, page_size=40) -> list[Row]`：完整链路 + 字段映射
- `map_row(item) -> Row`：单条记录字段映射，是唯一随上游字段改动需要动的地方

用 `httpx`（sync 即可）。超时可配。

### 行结构（网页类）
| 字段 | 来源键 |
|---|---|
| 单位名称 | `unitName` |
| 备案许可号 | `serviceLicence` |
| 域名 | `domain` |
| 单位性质 | `natureName` |
| 审核日期 | `updateRecordTime` |

其余字段忽略。

### server.py — FastAPI 单文件
- `GET /` → 返回 index.html
- `POST /api/query {search}` → 调 `icp.query_web(search)` → `{rows: [...]}`；异常/超时/识别失败 → `{error}`（友好文案，非堆栈）
- MIIT 基地址、超时、重试次数从环境变量读，带默认值

### index.html — 纯 vanilla
beianyuantou 风格：居中标题、搜索框 + 按钮、结果表格。回车提交。状态：加载中 / 空结果 / 错误。单文件浏览器直接可用。

## 错误处理

- 官方 500 → “工信部服务器异常”
- 滑块重试耗尽 → “验证码识别失败，请重试”
- 命中创宇盾拦截（响应含“当前访问疑似黑客攻击”）→ 提示稍后再试
- 网络/超时 → 友好提示

## 依赖

`fastapi`、`uvicorn`、`httpx`、`numpy`、`Pillow`。无 ML 运行时。

## 合规

仅访问**公开**的工信部备案查询接口（与 beianyuantou 及所有参考项目同一入口），单条、人工节奏查询；不做规模化抓取，不绕过站点验证码之外的任何机制。

## 测试

`test_icp.py`：
1. 保存一对 big/small 示例图 → 断言 `match_slider_offset` 能定位到缺口；
2. 一份示例 `queryByCondition` 响应 → 断言 `map_row` / `query_web` 产出正确行；
3. 用 httpx MockTransport 模拟官方错误 → 断言被转成 `{error}`。
