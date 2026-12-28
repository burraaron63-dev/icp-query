# ICP Query · ICP 备案查询

一个自包含的 ICP 备案查询服务：输入域名、单位名称或备案号，直连工信部官方接口返回备案信息。支持网站、APP、小程序、快应用四类查询，以及批量查询。工信部滑块验证码在本地用纯图像算法解决，无需 ML 模型、打码平台或 Python 运行时。

单个静态可执行文件，内嵌前端页面与接口文档，可在空目录中启动。

**Demo（UI 参考）：** <https://www.beianyuantou.com/icp-query> — 本项目界面与交互参考该站点。

## 界面预览

下图为界面参考的 beianyuantou 站点（本项目 UI 以此为蓝本，页面更精简）。注意：工信部滑块验证码在服务端自动完成；前端表单另带一个本站图形验证码用于防刷，与工信部验证码无关：

![界面参考](docs/web.png)

## 功能

- 按域名 / 单位名称 / 备案号查询**网站、APP、小程序、快应用**四类备案（`serviceType` = 1 / 6 / 7 / 8）；按单位名称查询即可得到该**企业**名下的全部备案
- **批量查询**：一次提交多个查询项（换行、逗号或空格分隔），按输入顺序逐条返回
- 直连工信部官方接口 `hlwicpfwc.miit.gov.cn`，返回真实数据
- 本地破解工信部滑块验证码（纯图像算法，无 ONNX / OpenCV / 打码平台依赖）
- 前端表单自带**图形验证码**防刷（无状态 HMAC token，服务端校验，无需 session 存储）
- **服务端内部接口**：`/internal/query` 用共享密钥鉴权，供自有后端做服务器间调用
- **入站限流**：按客户端 IP 滑动窗口限制查询频率，超限返回 429
- **出站限速与代理**：可配置固定代理与最小请求间隔，降低触发 WAF 封禁概率
- 验证码失败自动重试；自动携带 `__jsluid_s` Cookie 规避 WAF
- 零构建、零前端框架、零运行时依赖

## 运行

使用 Rust 1.92 或更新版本。页面随可执行文件一起构建。

```bash
cargo run --locked
# 或者构建后启动
cargo build --release --locked
./target/release/icp-query --host 127.0.0.1 --port 8000
```

打开 <http://127.0.0.1:8000>，输入域名（如 `qq.com`）查询。

在 macOS 上如默认 Xcode 无法链接而已装独立 Command Line Tools，用
`DEVELOPER_DIR=/Library/Developer/CommandLineTools cargo build --release --locked` 构建。

## Docker 部署

```bash
docker compose up -d --build
```

镜像为两阶段构建，运行阶段只有一个静态二进制（`alpine`，非 root，内置 `HEALTHCHECK`）。容器内监听 `0.0.0.0:8000`。所有[环境变量](#环境变量)均可通过 `-e` 或 compose 的 `environment` 注入。

## API

浏览器侧的查询接口都需要图形验证码。先取验证码，再带 `captcha_token` + `captcha_answer` 提交查询。

#### `GET /api/captcha` 取图形验证码

返回 `{"token": "...", "image": "data:image/png;base64,..."}`。`token` 随查询回传，`image` 直接用于 `<img src>`。

#### `POST /api/query` 单条查询

请求体：

| 字段 | 必填 | 默认 | 说明 |
|------|------|------|------|
| `search` | 是 | — | 域名、单位名称或备案号 |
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

返回 `{"results": [{"search": "baidu.com", "rows": [...]}, {"search": "qq.com", "error": "..."}]}`，按输入顺序逐条给出结果或错误，保留重复项并跳过空白项。

#### `GET /internal/query` 服务端内部查询

给自有后端做服务器间调用，用 `x-internal-key` 头共享密钥鉴权，**不需要图形验证码、也不受按 IP 限流约束**——调用方是自己的后端，不是匿名浏览器，限流与验证码由调用方在其公开页面上自行实施。密钥未配置或不匹配时返回 HTTP 401，比较为定长比较。

```bash
curl -s -H "x-internal-key: $ICP_INTERNAL_KEY" \
  "http://127.0.0.1:8000/internal/query?search=baidu.com&service_type=1"
```

查询参数：`search`（必填）、`service_type`（可选，默认 `1`）。成功返回 `{"rows": [...]}`，字段与 `/api/query` 一致。

#### 接口文档

`GET /openapi.json`、`/docs`、`/redoc` 提供 OpenAPI 说明与交互式文档。

字段校验错误使用 HTTP 422 和 `detail`；超出按 IP 限流返回 HTTP 429；业务错误（查询失败、验证码错误等）仍用 HTTP 200 加 `error`。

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
| `ICP_CAPTCHA_RETRIES` | `5` | 单个查询项的滑块重试上限 |
| `ICP_INTERNAL_KEY` | 空 | `/internal/query` 的共享密钥；留空则该接口一律返回 401 |
| `CAPTCHA_SECRET` | 每次启动随机 | 图形验证码 HMAC 密钥；设固定值可让 token 跨重启有效 |
| `CAPTCHA_TTL` | `300` | 图形验证码有效期（秒） |
| `RATE_LIMIT` | `10` | 每个 IP 在 `RATE_WINDOW` 内的最大查询次数；`≤0` 关闭限流 |
| `RATE_WINDOW` | `60` | 入站限流滑动窗口（秒） |
| `ICP_PROXIES` | 空 | 出站代理，逗号分隔，仅使用首个非空项 |
| `ICP_MIN_INTERVAL` | `0` | 相邻上游查询的最小启动间隔（秒），`0` 关闭；配合限速防封 |

### 使用其他数据源

默认直连工信部并在本地完成鉴权与滑块识别。仅当改用其他已授权接口时才需要下列选项，此时由该数据源自行鉴权。

| `ICP_API_FORMAT` | 向数据源提交的 POST 路径 | JSON 字段 |
|---|---|---|
| `condition`（默认） | `/icpAbbreviateInfo/queryByCondition` | `unitName`、`serviceType`、`pageNum`、`pageSize` |
| `typed` | `/query/{type}` | `search`、`pageNum`、`pageSize` |

`typed` 参考 [HG-ha/ICP_Query 的 Rust 查询接口](https://github.com/HG-ha/ICP_Query/blob/main/src/rust/src/routes/query.rs)，`service_type` 的 `1/6/7/8` 分别映射到 `web/app/mapp/kapp`。`ICP_API_TOKEN` 为可选的数据源 Bearer 令牌；远程发送令牌须使用 HTTPS，本机 HTTP 只允许 `127.0.0.1`、`[::1]` 或 `localhost`。启用令牌或 `typed` 格式时必须另行指定 `ICP_BASE`。

## 工作原理

默认直连时 [src/icp.rs](src/icp.rs) 复刻工信部官方查询链路：

1. **鉴权** — `authKey = md5("testtest" + 毫秒时间戳)`，POST `/auth` 换取 `params.bussiness` 令牌
2. **取验证码** — `/image/getCheckImagePoint` 返回背景大图与滑块小图（均为 PNG base64）
3. **解滑块** — [src/slider.rs](src/slider.rs) 量化颜色后用游程扫描定位缺口 x 偏移，纯 `png` 解码
4. **校验与查询** — `/image/checkImage` 用偏移量换取 `sign`，再带 `token/uuid/sign` 请求 `/icpAbbreviateInfo/queryByCondition`

第 2–4 步在重试循环中执行，识别失败自动重取验证码。每个查询项使用一次性的 `__jsluid_s` Cookie，并携带与原页面一致的 `User-Agent`、`Origin` 和 `Referer`。

> `Referer` 必须保留结尾斜杠（`https://beian.miit.gov.cn/`），否则上游 WAF 只对最后的查询请求返回 HTTP 403，而鉴权、取验证码、校验滑块三步全部正常——排查时极易误判为签名问题。

## 项目结构

| 文件 | 职责 |
|------|------|
| `src/icp.rs` | 工信部接口客户端：鉴权、滑块流程编排、查询、字段映射 |
| `src/slider.rs` | 滑块缺口识别：PNG 解码、颜色量化、游程扫描 |
| `src/captcha.rs` | 前端图形验证码：无状态 HMAC 签发 / 校验，内置位图字形 |
| `src/ratelimit.rs` | 入站限流：按 IP 的滑动窗口频率限制 |
| `src/input.rs` | 请求解析与校验，错误结构对齐 OpenAPI 约定 |
| `src/config.rs` | 环境变量解析与校验 |
| `src/lib.rs` | 路由与处理函数 |
| `src/http/` | FastAPI 生成的 OpenAPI 文档快照，随二进制内嵌 |
| `index.html` | 纯 HTML/CSS/JS 单页，编译进二进制 |
| `tests/` | 集成测试（API 契约、输入校验、命令行、真实上游冒烟）与滑块样张 |
| `Dockerfile` / `docker-compose.yml` | 两阶段构建与编排 |

## 测试

```bash
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

默认测试不连接线上备案服务：滑块算法用合成图片与一张真实验证码样张，查询流程用本地 mock 数据源。

`tests/api.rs` 中的 `live_single_then_batch` 使用真实上游，默认跳过。单条查询必须返回与域名匹配且备案号非空的记录，之后才执行两个域名的批量查询并核对输入顺序与每一条备案号：

```bash
cargo test --locked --test api -- --ignored --nocapture
```

## 交叉编译与部署

目标机没有 Docker 和 Rust 工具链时，在本地交叉编译静态二进制再上传即可。`ring` 带 C 代码，用 [zig](https://ziglang.org) 当交叉编译器最省事（`brew install zig`），无需装 musl-cross。

```bash
rustup target add x86_64-unknown-linux-musl
mkdir -p /tmp/zigwrap
cat > /tmp/zigwrap/zig-cc <<'EOF'
#!/bin/bash
# cc-rs 会追加自己的 --target 三元组，zig 解析不了，这里丢掉它。
args=()
for a in "$@"; do [[ $a == --target=* ]] && continue; args+=("$a"); done
exec zig cc -target x86_64-linux-musl "${args[@]}"
EOF
printf '#!/bin/sh\nexec zig ar "$@"\n' > /tmp/zigwrap/zig-ar
chmod +x /tmp/zigwrap/zig-cc /tmp/zigwrap/zig-ar

export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=/tmp/zigwrap/zig-cc
export CC_x86_64_unknown_linux_musl=/tmp/zigwrap/zig-cc
export AR_x86_64_unknown_linux_musl=/tmp/zigwrap/zig-ar
# Rust 自带的 musl CRT 会和 zig 的 crt1.o 撞 _start，交给 zig 提供。
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUSTFLAGS="-C link-self-contained=no"

cargo build --release --locked --target x86_64-unknown-linux-musl
```

产物约 4.7 MB，`statically linked`，不依赖目标机 glibc 版本，Debian 12 与 Ubuntu 24.04 同一个文件通用。

systemd 部署示例：

```ini
[Unit]
Description=ICP Query Service
After=network.target

[Service]
Type=simple
WorkingDirectory=/opt/icp-query
EnvironmentFile=/opt/icp-query/.env
ExecStart=/opt/icp-query/icp-query --host 0.0.0.0 --port 8000
Restart=on-failure
RestartSec=3

[Install]
WantedBy=multi-user.target
```

切换前先用备用端口（如 `--port 8001`）加载同一份 `.env` 做冒烟测试，确认同一查询返回正确再改 unit。**监听地址必须与原服务一致**：对外暴露的实例用 `0.0.0.0`，只供本机或网桥访问的实例用 `127.0.0.1`，否则会绕过上游的防火墙或反向代理限制。

## 范围与合规

- 支持网站 / APP / 小程序 / 快应用四类查询及批量查询；内置出站限速与入站限流，不含分布式抓取
- 仅访问**公开**的工信部备案查询接口（与上述 Demo 站点同一入口）
- 批量查询逐条串行、速度较慢，**请以人工节奏使用、勿滥用**；请遵守工信部服务条款与当地法律法规
- 上游会按来源 IP 限速：短时间内大量查询会出现 TCP 连接被丢弃，表现为请求超时。必要时用 `ICP_MIN_INTERVAL` 拉开间隔

## 致谢

核心查询流程与滑块算法参考开源项目 [HG-ha/ICP_Query](https://github.com/HG-ha/ICP_Query)。
