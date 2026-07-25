# ICP Query

一个自包含的 ICP 备案查询网页小工具，直接查询工信部官方接口（仅网页/域名类），UI 参考 beianyuantou。

## 安装

```bash
pip install -r requirements.txt
```

## 运行

```bash
uvicorn server:app --port 8000
```

然后在浏览器中打开 `http://127.0.0.1:8000`

## 环境变量

| 变量 | 默认值 | 说明 |
|------|--------|------|
| `ICP_BASE` | `https://hlwicpfwc.miit.gov.cn/icpproject_query/api` | 工信部备案查询 API 基础 URL |
| `ICP_TIMEOUT` | 30 | 单次请求超时时间（秒） |
| `ICP_CAPTCHA_RETRIES` | 5 | 滑块验证失败重试次数 |

## 项目结构

- **icp.py** — 工信部官方接口客户端
  - 鉴权（Token 获取）
  - 滑块验证码识别（纯 NumPy + Pillow，无 ML 模型）
  - ICP 备案信息查询
  
- **server.py** — FastAPI 服务
  - 提供单页应用（`GET /`）
  - POST `/api/query` 查询端点，接受 JSON：`{"search": "domain.com"}`

- **index.html** — 前端页面（纯 HTML/CSS/JavaScript，无框架）

## 测试

```bash
pytest
```

## 范围与合规说明

- **仅支持网页/域名类查询**（`serviceType=1`）
- 不支持 APP、小程序、快应用、批量查询
- 仅访问公开的工信部备案查询接口
- **请以人工节奏单条查询，勿滥用**
- 按照工信部服务条款与当地法律规范使用

## 致谢

核心查询流程与滑块算法参考开源项目 [HG-ha/ICP_Query](https://github.com/HG-ha/ICP_Query)
