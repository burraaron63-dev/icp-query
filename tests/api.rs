use std::{
    net::SocketAddr,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use axum::{
    Json, Router,
    extract::Path,
    http::{HeaderMap, StatusCode},
    routing::post,
};
use hmac::{Hmac, Mac};
use icp_query::{ApiFormat, Config, router};
use reqwest::Client;
use serde_json::{Value, json};
use sha2::Sha256;
use tokio::net::TcpListener;

const SECRET: &str = "local test secret";

// Original Python captcha token format with a known answer. The public API never exposes the answer.
fn signed(mut body: Value) -> Value {
    let expiry = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 60;
    let mut mac = Hmac::<Sha256>::new_from_slice(SECRET.as_bytes()).unwrap();
    mac.update(format!("abcd|{expiry}").as_bytes());
    body["captcha_token"] = json!(format!(
        "{expiry}.{}",
        hex::encode(mac.finalize().into_bytes())
    ));
    body["captcha_answer"] = json!(" AbCd ");
    body
}

async fn serve(app: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    format!("http://{addr}")
}

async fn lookup(Json(body): Json<Value>) -> Json<Value> {
    assert_eq!(body["pageNum"], 1);
    assert_eq!(body["pageSize"], 40);
    assert_eq!(body.as_object().unwrap().len(), 4);
    let row = match body["unitName"].as_str().unwrap() {
        "broken" => return Json(json!({"code":500})),
        "denied" => return Json(json!({"code":403})),
        "auth-required" => return Json(json!({"code":401,"params":{"list":[]}})),
        "refused" => return Json(json!({"code":400,"params":{"list":[]}})),
        "invalid" => return Json(json!({"success":true,"params":"invalid"})),
        "empty" => return Json(json!({"success":true,"params":null})),
        "example.com" => {
            assert_eq!(body["serviceType"], 1);
            json!({"unitName":"示例公司","domain":"example.com","natureName":null,"leaderName":"忽略"})
        }
        name => json!({"serviceName":name, "unitName":body["serviceType"].to_string()}),
    };
    Json(json!({"success":true,"params":{"list":[row]}}))
}

struct Api {
    client: Client,
    base: String,
}

impl Api {
    async fn start(limit: i64) -> Self {
        let mock = Router::new().route("/icpAbbreviateInfo/queryByCondition", post(lookup));
        Self::with_config(Config {
            base: serve(mock).await,
            rate_limit: limit,
            ..Default::default()
        })
        .await
    }

    async fn with_config(mut config: Config) -> Self {
        config.captcha_secret = Some(SECRET.into());
        Self {
            client: Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .unwrap(),
            base: serve(router(config)).await,
        }
    }

    async fn post(&self, route: &str, body: Value) -> Value {
        let res = self
            .client
            .post(format!("{}/api/{route}", self.base))
            .json(&body)
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let data: Value = res.json().await.unwrap();
        assert!(data.get("challenge").is_none());
        data
    }
}

// These checks use the same Rust router and HTTP client as the executable.
// Only the local form's signing key is fixed. No upstream endpoint is replaced.
fn check_live_record(item: &Value, domain: &str) {
    assert!(item.get("error").is_none(), "{domain}: {}", item["error"]);
    let rows = item["rows"].as_array().expect("missing rows");
    assert!(
        rows.iter().any(|row| {
            row["domain"]
                .as_str()
                .is_some_and(|s| s.eq_ignore_ascii_case(domain))
                && row["serviceLicence"]
                    .as_str()
                    .is_some_and(|s| !s.trim().is_empty())
        }),
        "{domain}: no matching domain with a filing number among {} rows",
        rows.len()
    );
    println!("{domain}: matching filing record found");
}

#[tokio::test]
#[ignore = "contacts the public filing service"]
async fn live_single_then_batch() {
    let api = Api::with_config(Config {
        min_interval: Duration::from_secs(3),
        ..Config::default()
    })
    .await;
    // Verify access before issuing any further live requests.
    let domain = "baidu.com";
    let item = api.post("query", signed(json!({"search":domain}))).await;
    check_live_record(&item, domain);

    let domains = ["qq.com", "jd.com"];
    let reply = api.post("batch", signed(json!({"searches":domains}))).await;
    let items = reply["results"].as_array().expect("missing batch results");
    assert_eq!(items.len(), domains.len());
    for (item, domain) in items.iter().zip(domains) {
        assert_eq!(item["search"], domain);
        check_live_record(item, domain);
    }
}

async fn typed_lookup(
    Path(kind): Path<String>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Json<Value> {
    assert_eq!(headers["authorization"], "Bearer test-credential");
    assert!(!headers.contains_key("cookie"));
    let term = body["search"].as_str().unwrap();
    assert_eq!(body, json!({"search":term,"pageNum":1,"pageSize":40}));
    Json(match term {
        "无记录" => json!({"code":200,"params":{"list":[],"total":0}}),
        "异常" => json!({"code":500,"message":"internal details"}),
        "拒绝" => json!({"code":403,"message":"internal details"}),
        "过期" => json!({"code":401,"message":"internal details"}),
        "无效" => json!({"code":200,"params":{"total":1}}),
        "失败" => json!({"code":405,"message":"internal details","params":{"list":[]}}),
        "矛盾" => {
            json!({"code":200,"success":false,"msg":"internal details","params":{"list":[]}})
        }
        _ => json!({"code":200,"params":{"list":[
            {"unitName":term,"serviceName":kind,"domain":null,"domainId":42,"cityId":7},
            {"unitName":"第二项","natureName":"企业","serviceLicence":"示例号-1"}
        ],"total":2,"pageNum":1,"pages":1}}),
    })
}

async fn typed_api() -> Api {
    let mock = Router::new().route("/registry/query/{kind}", post(typed_lookup));
    Api::with_config(Config {
        base: format!("{}/registry/", serve(mock).await),
        api_format: ApiFormat::Typed,
        api_token: Some("test-credential".into()),
        ..Config::default()
    })
    .await
}

#[tokio::test]
async fn verification_requirement_is_an_error_without_retries_or_a_second_form() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let requests = Arc::new(AtomicUsize::new(0));
    let counter = requests.clone();
    let mock = Router::new().route(
        "/icpAbbreviateInfo/queryByCondition",
        post(move || async move {
            counter.fetch_add(1, Ordering::SeqCst);
            Json(json!({"code":400,"success":false,"msg":"请完成安全验证","params":{"list":[]}}))
        }),
    );
    let api = Api::with_config(Config {
        base: serve(mock).await,
        ..Default::default()
    })
    .await;
    let reply = api
        .post("query", signed(json!({"search":"example.com"})))
        .await;
    assert_eq!(reply, json!({"error":"请完成安全验证"}));
    assert_eq!(requests.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn typed_source_keeps_the_original_public_contract() {
    let api = typed_api().await;
    let term = "示例 & 科技 + 服务/分部";
    for (number, kind) in [(1, "web"), (6, "app"), (7, "mapp"), (8, "kapp")] {
        let reply = api
            .post(
                "query",
                signed(json!({"search":term,"service_type":number})),
            )
            .await;
        assert_eq!(
            reply,
            json!({"rows":[
                {"unitName":term,"mainLicence":"","serviceLicence":"","domain":"","serviceName":kind,
                 "natureName":"","updateRecordTime":""},
                {"unitName":"第二项","mainLicence":"","serviceLicence":"示例号-1","domain":"","serviceName":"",
                 "natureName":"企业","updateRecordTime":""}
            ]})
        );
    }
}

#[tokio::test]
async fn typed_source_separates_missing_records_from_item_errors() {
    let api = typed_api().await;
    let data = api
        .post(
            "batch",
            signed(json!({
                "searches":["无记录","异常","拒绝","过期","无效","失败","矛盾","无记录"]
            })),
        )
        .await;
    assert_eq!(
        data,
        json!({"results":[
            {"search":"无记录","rows":[]},
            {"search":"异常","error":"工信部服务器异常"},
            {"search":"拒绝","error":"访问被拦截，请稍后再试"},
            {"search":"过期","error":"备案查询数据源认证失败"},
            {"search":"无效","error":"查询失败，请稍后再试"},
            {"search":"失败","error":"查询失败，请稍后再试"},
            {"search":"矛盾","error":"查询失败，请稍后再试"},
            {"search":"无记录","rows":[]}
        ]})
    );
}

#[tokio::test]
async fn authenticated_source_keeps_its_credentials_and_errors_private() {
    let mock = Router::new()
        .route("/query/web", post(async || StatusCode::UNAUTHORIZED))
        .route(
            "/query/app",
            post(async || axum::response::Redirect::temporary("/query/web")),
        )
        .route(
            "/icpAbbreviateInfo/queryByCondition",
            post(async |headers: HeaderMap| {
                Json(json!({"success":false,"msg":headers["authorization"].to_str().unwrap()}))
            }),
        );
    let base = serve(mock).await;
    for (api_format, kind, expected) in [
        (ApiFormat::Typed, 1, "备案查询数据源认证失败"),
        (ApiFormat::Typed, 6, "查询失败，请稍后再试"),
        (ApiFormat::Condition, 1, "查询失败，请稍后再试"),
    ] {
        let api = Api::with_config(Config {
            base: base.clone(),
            api_format,
            api_token: Some("test-only-token".into()),
            retries: 1,
            ..Config::default()
        })
        .await;
        let reply = api
            .post(
                "query",
                signed(json!({"search":"示例","service_type":kind})),
            )
            .await;
        assert_eq!(reply, json!({"error":expected}));
    }
}

#[tokio::test]
async fn local_http_credentials_never_go_through_the_configured_proxy() {
    let proxy = serve(Router::new().fallback(async || StatusCode::UNAUTHORIZED)).await;
    let mock = Router::new().route("/query/{kind}", post(typed_lookup));
    let api = Api::with_config(Config {
        base: serve(mock).await,
        api_format: ApiFormat::Typed,
        api_token: Some("test-credential".into()),
        proxy: Some(reqwest::Proxy::all(proxy).unwrap()),
        ..Config::default()
    })
    .await;
    assert_eq!(
        api.post("query", signed(json!({"search":"无记录"}))).await,
        json!({"rows":[]})
    );
}

#[tokio::test]
async fn original_page_captcha_and_documentation() {
    let api = Api::start(1).await;
    let html = api
        .client
        .get(&api.base)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert_eq!(html, include_str!("../index.html"));
    assert!(html.contains("ICP 备案查询"));
    assert!(!html.contains("/api/verify"));
    let data: Value = api
        .client
        .get(format!("{}/api/captcha", api.base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(
        data["image"]
            .as_str()
            .unwrap()
            .starts_with("data:image/png;base64,")
    );
    assert!(data["token"].as_str().unwrap().contains('.'));
    assert_eq!(data.as_object().unwrap().len(), 2);
    for route in ["docs", "redoc", "docs/oauth2-redirect", "openapi.json"] {
        let res = api
            .client
            .get(format!("{}/{route}", api.base))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 200);
        if route == "openapi.json" {
            let schema: Value = res.json().await.unwrap();
            assert_eq!(schema["paths"].as_object().unwrap().len(), 5);
            assert_eq!(
                schema["components"]["schemas"]["Query"]["properties"]["service_type"]["default"],
                1
            );
        }
    }
}

#[tokio::test]
async fn original_routes_redirects_and_method_errors() {
    let api = Api::start(1).await;
    for route in ["verify", "cancel"] {
        let res = api
            .client
            .post(format!("{}/api/{route}", api.base))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 404);
        assert_eq!(
            res.json::<Value>().await.unwrap(),
            json!({"detail":"Not Found"})
        );
    }
    let res = api
        .client
        .get(format!("{}/api/query", api.base))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 405);
    assert_eq!(res.headers()["allow"], "POST");
    assert_eq!(
        res.json::<Value>().await.unwrap(),
        json!({"detail":"Method Not Allowed"})
    );
    let res = api
        .client
        .post(format!("{}/api/batch/?x=1", api.base))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 307);
    assert_eq!(
        res.headers()["location"],
        format!("{}/api/batch?x=1", api.base)
    );
}

#[tokio::test]
async fn single_request_returns_final_rows_for_all_service_types() {
    let api = Api::start(4).await;
    let data = api
        .post("query", signed(json!({"search":" example.com "})))
        .await;
    assert_eq!(
        data,
        json!({"rows":[{"unitName":"示例公司","mainLicence":"","serviceLicence":"","domain":"example.com","serviceName":"","natureName":"","updateRecordTime":""}]})
    );
    for kind in [6, 7, 8] {
        let data = api
            .post(
                "query",
                signed(json!({"search":"测试应用","service_type":kind.to_string()})),
            )
            .await;
        assert_eq!(data["rows"][0]["serviceName"], "测试应用");
        assert_eq!(data["rows"][0]["unitName"], kind.to_string());
    }
}

#[tokio::test]
async fn batch_is_one_request_and_preserves_each_item_and_duplicate_in_order() {
    let api = Api::start(1).await;
    let data = api
        .post(
            "batch",
            signed(json!({"searches":[" 应用 ","  ","broken","empty","应用"],"service_type":6})),
        )
        .await;
    let items = data["results"].as_array().unwrap();
    assert_eq!(items.len(), 4);
    assert_eq!(items[0]["search"], "应用");
    assert_eq!(items[0]["rows"][0]["serviceName"], "应用");
    assert_eq!(
        items[1],
        json!({"search":"broken","error":"工信部服务器异常"})
    );
    assert_eq!(items[2], json!({"search":"empty","rows":[]}));
    assert_eq!(items[3], items[0]);
}

#[tokio::test]
async fn old_requests_do_not_hit_new_size_or_count_limits() {
    let api = Api::start(1).await;
    let data = api
        .post(
            "batch",
            signed(
                json!({"searches":vec!["test";101],"service_type":99,"ignored":"x".repeat(70000)}),
            ),
        )
        .await;
    let items = data["results"].as_array().unwrap();
    assert_eq!(items.len(), 101);
    assert!(
        items
            .iter()
            .all(|item| *item == json!({"search":"test","error":"不支持的查询类型"}))
    );
}

#[tokio::test]
async fn validation_order_and_shared_ip_limit() {
    let api = Api::start(5).await;
    for (route, body, expected) in [
        ("query", json!({"search":" "}), "请输入查询内容"),
        ("batch", json!({"searches":[" "]}), "请输入查询内容"),
        (
            "query",
            json!({"search":"x","captcha_token":"bad","captcha_answer":"zz"}),
            "验证码错误，请重试",
        ),
        ("batch", json!({"searches":["x"]}), "验证码错误，请重试"),
        (
            "query",
            signed(json!({"search":"x","service_type":99})),
            "不支持的查询类型",
        ),
    ] {
        assert_eq!(api.post(route, body).await, json!({"error":expected}));
    }
    let denied = api
        .client
        .post(format!("{}/api/batch", api.base))
        .json(&json!({"searches":["x"]}))
        .send()
        .await
        .unwrap();
    assert_eq!(denied.status(), 429);
    assert_eq!(
        denied.json::<Value>().await.unwrap(),
        json!({"error":"请求过于频繁，请稍后再试"})
    );
}

#[tokio::test]
async fn failures_return_error_in_the_original_envelope() {
    let api = Api::start(5).await;
    for (search, error) in [
        ("broken", "工信部服务器异常"),
        ("denied", "访问被拦截，请稍后再试"),
        ("auth-required", "备案查询数据源认证失败"),
        ("refused", "查询失败，请稍后再试"),
        ("invalid", "查询失败，请稍后再试"),
    ] {
        assert_eq!(
            api.post("query", signed(json!({"search":search}))).await,
            json!({"error":error})
        );
    }
}

// The deployed Python exposes this trusted entry point for the beian-site backend.
#[tokio::test]
async fn internal_endpoint_requires_the_shared_key_and_returns_main_licence() {
    let mock = Router::new().route("/icpAbbreviateInfo/queryByCondition", post(lookup));
    let api = Api::with_config(Config {
        base: serve(mock).await,
        internal_key: Some("s3cret-key".into()),
        rate_limit: 0,
        ..Default::default()
    })
    .await;

    let unauthorized = json!({"error":"invalid or missing x-internal-key"});
    for headers in [vec![], vec![("x-internal-key", "wrong")]] {
        let mut request = api
            .client
            .get(format!("{}/internal/query?search=example.com", api.base));
        for (name, value) in headers {
            request = request.header(name, value);
        }
        let response = request.send().await.unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(response.json::<Value>().await.unwrap(), unauthorized);
    }

    // A valid key needs no graphic captcha and is not rate limited.
    let response = api
        .client
        .get(format!("{}/internal/query?search=example.com", api.base))
        .header("x-internal-key", "s3cret-key")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.json::<Value>().await.unwrap(),
        json!({"rows":[{
            "unitName":"示例公司", "mainLicence":"", "serviceLicence":"",
            "domain":"example.com", "serviceName":"", "natureName":"", "updateRecordTime":""
        }]})
    );
}

#[tokio::test]
async fn internal_endpoint_validates_parameters_and_stays_closed_without_a_key() {
    let mock = Router::new().route("/icpAbbreviateInfo/queryByCondition", post(lookup));
    let api = Api::with_config(Config {
        base: serve(mock).await,
        internal_key: Some("s3cret-key".into()),
        rate_limit: 0,
        ..Default::default()
    })
    .await;
    let authorized = |path: String| {
        api.client
            .get(format!("{}{path}", api.base))
            .header("x-internal-key", "s3cret-key")
            .send()
    };

    // FastAPI rejects a missing query parameter before the handler runs.
    let response = authorized("/internal/query".into()).await.unwrap();
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        response.json::<Value>().await.unwrap(),
        json!({"detail":[{"type":"missing","loc":["query","search"],"msg":"Field required","input":null}]})
    );

    let response = authorized("/internal/query?search=x&service_type=abc".into())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        response.json::<Value>().await.unwrap()["detail"][0]["type"],
        "int_parsing"
    );

    // Blank input short-circuits before any upstream call, as HTTP 200.
    let response = authorized("/internal/query?search=%20%20".into())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.json::<Value>().await.unwrap(),
        json!({"error":"请输入查询内容"})
    );

    // service_type reaches the upstream request, and percent-encoded UTF-8 survives.
    let response = authorized("/internal/query?search=%E8%85%BE%E8%AE%AF&service_type=7".into())
        .await
        .unwrap();
    let body = response.json::<Value>().await.unwrap();
    assert_eq!(body["rows"][0]["serviceName"], "腾讯");

    // Without a configured key the endpoint always refuses, even with a header.
    let closed = Api::with_config(Config {
        base: serve(Router::new().route("/icpAbbreviateInfo/queryByCondition", post(lookup))).await,
        internal_key: None,
        rate_limit: 0,
        ..Default::default()
    })
    .await;
    let response = closed
        .client
        .get(format!("{}/internal/query?search=example.com", closed.base))
        .header("x-internal-key", "s3cret-key")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}
