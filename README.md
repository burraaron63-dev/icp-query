# ICP Query · ICP 备案查询

一个自包含的 ICP 备案查询网页小工具：输入域名或单位名称，直接查询工信部官方接口并返回网站备案信息。
不依赖任何第三方查询服务，滑块验证码在本地用纯 NumPy + Pillow 解决，无需 ML 模型。

**Demo（UI 参考）：** <https://www.beianyuantou.com/icp-query> — 本项目界面与交互参考该站点。

## 界面预览

下图为界面参考的 beianyuantou 站点（本项目 UI 以此为蓝本；本项目页面更精简，且验证码在服务端自动完成，前端无验证码输入框）：

![界面参考](docs/web.png)

## 功能

- 按域名 / 单位名称查询**网站备案**（`serviceType=1`）
- 直连工信部官方接口 `hlwicpfwc.miit.gov.cn`，返回真实数据
- 本地破解滑块验证码（纯图像算法，无 ONNX / OpenCV / 打码平台依赖）
- 验证码失败自动重试；自动携带 `__jsluid_s` Cookie 规避 WAF
- 一个页面 + 一个 API，零构建、零前端框架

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

## API

`POST /api/query`，请求体 `{"search": "域名或单位名称"}`：

```bash
curl -s -X POST http://127.0.0.1:8000/api/query \
  -H "Content-Type: application/json" \
  -d '{"search": "baidu.com"}'
```

成功返回 `{"rows": [...]}`，失败返回 `{"error": "友好提示"}`。

```json
{
  "rows": [
    {
      "unitName": "北京百度网讯科技有限公司",
      "serviceLicence": "京ICP证030173号-1",
      "domain": "baidu.com",
      "natureName": "企业",
      "updateRecordTime": "2019-05-16 16:06:21"
    }
  ]
}
```

### 返回字段

| 字段 | 含义 |
|------|------|
| `unitName` | 单位名称 |
| `serviceLicence` | 备案许可号 |
| `domain` | 域名 |
| `natureName` | 单位性质（企业 / 个人 等） |
| `updateRecordTime` | 审核通过时间 |

## 环境变量

| 变量 | 默认值 | 说明 |
|------|--------|------|
| `ICP_BASE` | `https://hlwicpfwc.miit.gov.cn/icpproject_query/api` | 工信部备案查询 API 基础 URL |
| `ICP_TIMEOUT` | `30` | 单次请求超时时间（秒） |
| `ICP_CAPTCHA_RETRIES` | `5` | 滑块验证失败重试次数 |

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
| `server.py` | FastAPI：`GET /` 提供页面，`POST /api/query` 查询端点 |
| `index.html` | 纯 HTML/CSS/JS 单页，无框架无构建 |
| `test_icp.py` / `test_server.py` | 单元测试（滑块算法、字段映射、完整流程、API 错误处理） |

## 测试

```bash
pytest
```

滑块算法与查询流程用合成图片和 `httpx.MockTransport` 离线测试，无需联网。

## 范围与合规

- **仅支持网站/域名类查询**（`serviceType=1`）；不含 APP、小程序、快应用、批量查询、代理池
- 仅访问**公开**的工信部备案查询接口（与上述 Demo 站点同一入口）
- **请以人工节奏单条查询，勿滥用**；请遵守工信部服务条款与当地法律法规

## 致谢

核心查询流程与滑块算法参考开源项目 [HG-ha/ICP_Query](https://github.com/HG-ha/ICP_Query)。
