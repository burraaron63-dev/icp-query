# ICP Query Rust 版

Rust 可执行文件内嵌原版 [index.html](index.html) 和接口文档，可在空目录中独立启动。默认沿用原 Python 版的工信部查询地址，不需要安装 Python、另起查询服务或设置环境变量。原 Python 入口及默认 Docker 部署保留。

直连查询已跑通，功能与 Python 版等价：Rust 版自己完成上游鉴权和滑块验证，不依赖 Python、ONNX 或打码平台。实测 `baidu.com`（网站）、`北京百度网讯科技有限公司`（企业单位名称）、`微信`（APP）均返回真实备案记录，与 Python 版逐字段一致；`腾讯` 的小程序、快应用查询上游确实没有记录，两版同样返回空列表。

滑块识别是概率性的，单次可能认不出缺口。`ICP_CAPTCHA_RETRIES`（默认 5）会自动重取验证码重试，与 Python 版行为相同。

## 运行

使用 Rust 1.92 或更新版本。页面随可执行文件一起构建，运行时无需 Python。

```bash
cargo run --locked
# 或者构建后启动
cargo build --release --locked
./target/release/icp-query --host 127.0.0.1 --port 8000
```

打开 <http://127.0.0.1:8000>。在 macOS 上如默认 Xcode 无法链接且已装独立 Command Line Tools，可用 `DEVELOPER_DIR=/Library/Developer/CommandLineTools cargo build --release --locked` 构建。

Rust 版有独立的 Docker 配置，默认也使用端口 8000。避免和原服务同时占用同一个宿主端口。

```bash
docker compose -f docker-compose.rust.yml up -d --build
```

## 调用方式

[原版 API 文档](README.md#api) 中的请求和响应示例仍适用。

| 路径 | 行为 |
|---|---|
| `GET /` | 原版单页 |
| `GET /api/captcha` | 返回 `token` 和 PNG data URI `image`，签名沿用 HMAC-SHA256 |
| `POST /api/query` | 返回 `{"rows":[...]}` 或 `{"error":"..."}` |
| `POST /api/batch` | 一次校验整批，按输入顺序逐项返回 `results`，保留重复项并跳过空白 |
| `GET /internal/query` | 服务端内部查询，`x-internal-key` 共享密钥鉴权，无图形验证码、不受按 IP 限流约束 |
| `GET /openapi.json`、`/docs`、`/redoc` | 原 FastAPI 生成的接口说明快照 |

字段校验错误使用 HTTP 422 和 `detail`。查询接口共享每个 IP 的滑动窗口，超限返回 HTTP 429。业务错误仍用 HTTP 200。没有额外的验证会话、弹窗或每批 100 项的限制。

## 工作原理

默认直连时 [src/icp.rs](src/icp.rs) 复刻工信部官方查询链路，与 `icp.py` 的四步一致：

1. **鉴权** — `authKey = md5("testtest" + 毫秒时间戳)`，POST `/auth` 换取 `params.bussiness` 令牌
2. **取验证码** — `/image/getCheckImagePoint` 返回背景大图与滑块小图（均为 PNG base64）
3. **解滑块** — [src/slider.rs](src/slider.rs) 量化颜色后用游程扫描定位缺口 x 偏移，纯 `png` 解码，无 ML 模型
4. **校验与查询** — `/image/checkImage` 用偏移量换取 `sign`，再带 `token/uuid/sign` 请求 `/icpAbbreviateInfo/queryByCondition`

第 2–4 步在重试循环中执行。每个查询项使用一次性的 `__jsluid_s` Cookie，并携带与原页面一致的 `User-Agent`、`Origin` 和 `Referer`；`Referer` 必须保留结尾斜杠，否则上游 WAF 直接返回 HTTP 403。

只有在使用默认地址、`condition` 格式且未设置 `ICP_API_TOKEN` 时才走这条本地链路；配置了自定义数据源时按下节的格式转发，由该数据源自行鉴权。

## 可选配置

`ICP_BASE` 默认与 [icp.py](icp.py) 一致。仅在使用其他授权接口或本地测试时才需要覆盖。原网页始终调用 `/api/query` 和 `/api/batch`，以下选项只影响服务端发出的请求。

| `ICP_API_FORMAT` | 向数据源提交的 POST 路径 | JSON 字段 |
|---|---|---|
| `condition`（默认） | `/icpAbbreviateInfo/queryByCondition` | `unitName`、`serviceType`、`pageNum`、`pageSize` |
| `typed` | `/query/{type}` | `search`、`pageNum`、`pageSize` |

`typed` 参考 [HG-ha/ICP_Query 的 Rust 查询接口](https://github.com/HG-ha/ICP_Query/blob/main/src/rust/src/routes/query.rs)。网站、APP、小程序、快应用的 `service_type` 分别由 `1/6/7/8` 映射到 `web/app/mapp/kapp`。数据源成功响应需包含 `code=200` 和数组 `params.list`。空数组表示未查到记录，认证失败、拒绝访问和响应格式异常会返回 `error`。

两种格式都沿用原版的 `pageNum=1` 和 `pageSize=40`，只返回原版七个公开字段。批量查询逐条串行执行。服务不会自动切换数据源，也不会转发浏览器的认证头、Cookie 或本站验证码。

- `ICP_API_TOKEN` 为可选的数据源 Bearer 令牌，只填写令牌本身。远程发送令牌须使用 HTTPS。本机 HTTP 只允许 `127.0.0.1`、`[::1]` 或 `localhost`，带令牌时直连。启用令牌或 `typed` 格式时必须提供 `ICP_BASE`。
- `ICP_TIMEOUT` 默认 30 秒。`ICP_CAPTCHA_RETRIES` 控制单个查询项的滑块重试上限，默认 5 次，默认直连和自定义 `condition` 地址都适用；`typed` 模式每项只请求一次。拒绝访问时不会反复请求。
- `ICP_PROXIES` 只使用首个非空固定代理，`ICP_MIN_INTERVAL` 控制相邻查询的最小启动间隔，默认 0 秒。
- `ICP_INTERNAL_KEY` 是 `/internal/query` 的共享密钥，原样读取不做裁剪。未设置或为空时该接口一律返回 HTTP 401。密钥比较为定长比较，不因首字节不同而提前返回。
- `CAPTCHA_SECRET` 默认每次启动随机生成。固定非空密钥可保持原版签名兼容。`CAPTCHA_TTL` 默认 300 秒。
- `RATE_LIMIT` 默认 10，非正值关闭。`RATE_WINDOW` 默认 60 秒。

## 验证

`tests/api.rs` 中的 `live_single_then_batch` 使用真实上游，默认跳过。单条查询必须返回与域名匹配且备案号非空的记录，之后才会执行两个域名的批量查询，并核对输入顺序和每一条备案号。只有返回 HTTP 200 或空列表都不能通过这项检查。

以下默认测试不连接线上备案服务。

```bash
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

安装原版 Python 测试依赖后，可额外执行跨版本对照。脚本使用临时回环端口，替换 Python 查询函数，分别用两种格式向 Rust 提供相同的本地样例数据。覆盖域名、单位名称、备案号、各类应用名称、批量查询和错误响应。

```bash
cargo build --release --locked
python tests/compare_api.py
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

替换既有 Python 服务时保留原目录和 venv，只改 systemd 的 `ExecStart`，这样回滚只需还原 unit 文件：

```ini
[Service]
WorkingDirectory=/opt/icp-query
EnvironmentFile=/opt/icp-query/.env
ExecStart=/opt/icp-query/icp-query --host 0.0.0.0 --port 8000
```

切换前先用备用端口（如 `--port 8001`）加载同一份 `.env` 做冒烟测试，和仍在运行的 Python 实例逐条比对同一查询的 JSON，确认一致再改 unit。监听地址必须与原服务一致：对外暴露的实例用 `0.0.0.0`，只供本机或网桥访问的实例用 `127.0.0.1`，否则会绕过上游的防火墙或反向代理限制。
