//! Filing lookups use the original base URL unless explicitly overridden.
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use md5::{Digest, Md5};
use reqwest::{
    Client, StatusCode,
    header::{self, HeaderMap, HeaderValue},
};
use serde_json::{Value, json};
use tokio::{sync::Mutex, time::Instant};

use crate::{ApiFormat, Config, config::DEFAULT_BASE, slider};

const FAILED: &str = "查询失败，请稍后再试";
const BLOCKED: &str = "访问被拦截，请稍后再试";
const UNAUTHORIZED: &str = "备案查询数据源认证失败";
const SERVER_ERROR: &str = "工信部服务器异常";
const TOKEN_FAILED: &str = "获取令牌失败，请稍后再试";
const CAPTCHA_FAILED: &str = "验证码识别失败，请重试";

// The upstream filing portal answers only requests that look like its own page.
const BROWSER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                             (KHTML, like Gecko) Chrome/101.0.4951.41 Safari/537.36 \
                             Edg/101.0.1210.32";
const PORTAL: &str = "https://beian.miit.gov.cn";
// The WAF rejects a Referer without the trailing slash the portal page sends.
const PORTAL_PAGE: &str = "https://beian.miit.gov.cn/";

pub struct Upstream {
    client: Result<Client, &'static str>,
    base: String,
    format: ApiFormat,
    token: Option<String>,
    /// Authenticate and solve the slider locally instead of trusting a configured source.
    native: bool,
    interval: Duration,
    attempts: usize,
    last_request: Mutex<Option<Instant>>,
}

impl Upstream {
    fn build_client(config: &Config, native: bool) -> Result<Client, &'static str> {
        let url = config.source_url()?;
        let mut builder = Client::builder()
            .timeout(config.timeout)
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy();
        if native {
            let mut headers = HeaderMap::new();
            headers.insert(header::USER_AGENT, HeaderValue::from_static(BROWSER_AGENT));
            headers.insert(header::ORIGIN, HeaderValue::from_static(PORTAL));
            headers.insert(header::REFERER, HeaderValue::from_static(PORTAL_PAGE));
            headers.insert(
                header::ACCEPT,
                HeaderValue::from_static("application/json, text/plain, */*"),
            );
            builder = builder.default_headers(headers);
        }
        // Plain HTTP with a token is only allowed over a direct loopback connection.
        if let Some(proxy) = &config.proxy
            && (config.api_token.is_none() || url.scheme() == "https")
        {
            builder = builder.proxy(proxy.clone());
        }
        builder.build().map_err(|_| FAILED)
    }

    pub fn new(config: Config) -> Self {
        let base = config.base.trim_end_matches('/');
        // Only the original endpoint speaks the auth plus slider handshake.
        let native = base == DEFAULT_BASE
            && config.api_format == ApiFormat::Condition
            && config.api_token.is_none();
        let attempts = if config.api_format == ApiFormat::Typed {
            1
        } else {
            config.retries.max(1)
        };
        Self {
            client: Self::build_client(&config, native),
            base: base.to_owned(),
            format: config.api_format,
            token: config.api_token,
            native,
            interval: config.min_interval,
            attempts,
            last_request: Mutex::new(None),
        }
    }

    async fn throttle(&self) {
        if self.interval.is_zero() {
            return;
        }
        // Serialize start times only. Network I/O proceeds outside the lock.
        let mut last = self.last_request.lock().await;
        if let Some(start) = *last {
            let remaining = self.interval.saturating_sub(start.elapsed());
            if !remaining.is_zero() {
                tokio::time::sleep(remaining).await;
            }
        }
        *last = Some(Instant::now());
    }

    pub async fn query(&self, search: &str, service_type: i64) -> Result<Vec<Value>, String> {
        let kind = match service_type {
            1 => "web",
            6 => "app",
            7 => "mapp",
            8 => "kapp",
            _ => return Err("不支持的查询类型".into()),
        };
        let client = self.client.as_ref().map_err(|&error| error)?;
        if self.native {
            self.throttle().await;
            return self.query_native(client, search, service_type).await;
        }
        let (url, body) = match self.format {
            ApiFormat::Condition => (
                format!("{}/icpAbbreviateInfo/queryByCondition", self.base),
                json!({"pageNum":1, "pageSize":40, "unitName":search, "serviceType":service_type}),
            ),
            ApiFormat::Typed => (
                format!("{}/query/{kind}", self.base),
                json!({"pageNum":1, "pageSize":40, "search":search}),
            ),
        };
        let mut last = FAILED.to_owned();
        self.throttle().await;
        for _ in 0..self.attempts {
            let mut request = client.post(&url).json(&body);
            if let Some(token) = &self.token {
                request = request.bearer_auth(token);
            }
            let response = request.send().await.map_err(transport_failure)?;
            let data = read_response(response, "查询").await?;
            if let Some(message) = self.failure_message(&data)? {
                last = message.to_owned();
                if message.contains("验证") || message.contains("认证") {
                    break;
                }
                continue;
            }
            return match data["params"].get("list") {
                Some(Value::Array(items)) => items.iter().map(map_row).collect(),
                None | Some(Value::Null)
                    if self.format == ApiFormat::Condition
                        && data["success"] == true
                        && (data["params"].is_null() || data["params"].is_object()) =>
                {
                    Ok(Vec::new())
                }
                _ => Err(FAILED.into()),
            };
        }
        Err(last)
    }

    /// Reproduce the portal's own flow: authenticate, solve the slider, then query.
    async fn query_native(
        &self,
        client: &Client,
        search: &str,
        service_type: i64,
    ) -> Result<Vec<Value>, String> {
        // The WAF expects the session cookie its page would have planted.
        let cookie = format!("__jsluid_s={}", hex::encode(rand::random::<[u8; 16]>()));
        let token = self.auth(client, &cookie).await?;
        let body =
            json!({"pageNum":1, "pageSize":40, "unitName":search, "serviceType":service_type});
        let mut last = CAPTCHA_FAILED.to_owned();
        for _ in 0..self.attempts {
            // A missed gap only costs another captcha, so retry without surfacing it.
            let Some((uuid, sign)) = self.solve(client, &cookie, &token).await? else {
                continue;
            };
            let response = client
                .post(format!("{}/icpAbbreviateInfo/queryByCondition", self.base))
                .header(header::COOKIE, &cookie)
                .header("token", &token)
                .header("uuid", uuid)
                .header("sign", sign)
                .json(&body)
                .send()
                .await
                .map_err(transport_failure)?;
            let data = read_response(response, "查询").await?;
            if let Some(message) = self.failure_message(&data)? {
                last = message.to_owned();
                continue;
            }
            return match data["params"].get("list") {
                Some(Value::Array(items)) => items.iter().map(map_row).collect(),
                None | Some(Value::Null)
                    if data["success"] == true
                        && (data["params"].is_null() || data["params"].is_object()) =>
                {
                    Ok(Vec::new())
                }
                _ => Err(FAILED.into()),
            };
        }
        Err(last)
    }

    /// Exchange a timestamped MD5 challenge for the short-lived business token.
    async fn auth(&self, client: &Client, cookie: &str) -> Result<String, String> {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let auth_key = hex::encode(Md5::digest(format!("testtest{stamp}")));
        let response = client
            .post(format!("{}/auth", self.base))
            .header(header::COOKIE, cookie)
            .form(&[("authKey", auth_key), ("timeStamp", stamp.to_string())])
            .send()
            .await
            .map_err(transport_failure)?;
        let data = read_response(response, "鉴权").await?;
        data["params"]["bussiness"]
            .as_str()
            .filter(|token| !token.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| {
                eprintln!("备案查询上游未返回业务令牌");
                TOKEN_FAILED.to_owned()
            })
    }

    /// Fetch a slider challenge and trade the solved offset for a query signature.
    /// `Ok(None)` means the challenge was unusable and a fresh one should be drawn.
    async fn solve(
        &self,
        client: &Client,
        cookie: &str,
        token: &str,
    ) -> Result<Option<(String, String)>, String> {
        let challenge = client
            .post(format!("{}/image/getCheckImagePoint", self.base))
            .header(header::COOKIE, cookie)
            .header("token", token)
            .json(&json!({"clientUid": client_uid()}))
            .send()
            .await
            .map_err(transport_failure)?;
        let data = read_response(challenge, "获取验证码").await?;
        let params = &data["params"];
        let (Some(uuid), Some(big), Some(small)) = (
            params["uuid"].as_str(),
            params["bigImage"].as_str(),
            params["smallImage"].as_str(),
        ) else {
            return Ok(None);
        };
        let Some(offset) = slider::match_slider_offset(small, big) else {
            return Ok(None);
        };
        let checked = client
            .post(format!("{}/image/checkImage", self.base))
            .header(header::COOKIE, cookie)
            .header("token", token)
            .json(&json!({"key": uuid, "value": offset.to_string()}))
            .send()
            .await
            .map_err(transport_failure)?;
        let data = read_response(checked, "校验验证码").await?;
        if data["success"] != true {
            return Ok(None);
        }
        match data["params"].as_str().filter(|sign| !sign.is_empty()) {
            Some(sign) => Ok(Some((uuid.to_owned(), sign.to_owned()))),
            None => Ok(None),
        }
    }

    // Only explicit business failures from a configurable source may be retried.
    fn failure_message<'a>(&self, data: &'a Value) -> Result<Option<&'a str>, &'a str> {
        let code = data["code"]
            .as_i64()
            .or_else(|| data["code"].as_str()?.parse().ok());
        let message = if self.token.is_none() && self.format == ApiFormat::Condition {
            data["msg"].as_str().filter(|m| !m.is_empty())
        } else {
            None
        };
        let result = match code {
            Some(401) => Err(UNAUTHORIZED),
            Some(403 | 429) => Err(BLOCKED),
            Some(500) => Err(SERVER_ERROR),
            Some(400..=599) => Err(message.unwrap_or(FAILED)),
            _ if self.format == ApiFormat::Typed
                && (code != Some(200) || data.get("success").is_some_and(|s| s != true)) =>
            {
                Err(FAILED)
            }
            _ if data["success"] == false => Ok(Some(message.unwrap_or(FAILED))),
            _ => Ok(None),
        };
        if !matches!(result, Ok(None)) {
            match code {
                Some(n @ 100..=599) => eprintln!("备案查询上游业务失败 code={n}"),
                _ => eprintln!("备案查询上游业务失败"),
            }
        }
        result
    }
}

/// The captcha endpoint keys challenges by a browser-style client id.
fn client_uid() -> String {
    let mut bytes = rand::random::<[u8; 16]>();
    bytes[6] = (bytes[6] & 0x0f) | 0x40; // UUID version 4
    bytes[8] = (bytes[8] & 0x3f) | 0x80; // RFC 4122 variant
    let hex = hex::encode(bytes);
    format!(
        "point-{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

// Keep URLs, search terms, authentication headers and response bodies out of logs.
fn transport_failure(err: reqwest::Error) -> &'static str {
    let stage = if err.is_timeout() {
        "请求超时"
    } else if err.is_connect() {
        "建立连接失败"
    } else if err.is_body() {
        "读取响应失败"
    } else {
        "网络请求失败"
    };
    eprintln!("备案查询上游{stage}");
    FAILED
}

async fn read_response(
    mut response: reqwest::Response,
    stage: &str,
) -> Result<Value, &'static str> {
    let status = response.status();
    if !status.is_success() {
        eprintln!("备案查询上游{stage} HTTP {}", status.as_u16());
    }
    if status == StatusCode::UNAUTHORIZED {
        return Err(UNAUTHORIZED);
    }
    if matches!(
        status,
        StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS
    ) {
        return Err(BLOCKED);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(transport_failure)? {
        if bytes.len() + chunk.len() > 4 * 1024 * 1024 {
            return Err(FAILED);
        }
        bytes.extend_from_slice(&chunk);
    }
    if String::from_utf8_lossy(&bytes).contains("当前访问疑似黑客攻击") {
        return Err(BLOCKED);
    }
    if status.is_server_error() {
        return Err(SERVER_ERROR);
    }
    if !status.is_success() {
        return Err(FAILED);
    }
    serde_json::from_slice(&bytes).map_err(|_| {
        eprintln!("备案查询上游响应不是有效 JSON");
        FAILED
    })
}

// The original map_row keeps nonempty values and replaces missing or falsy fields.
fn map_row(item: &Value) -> Result<Value, String> {
    let obj = item.as_object().ok_or(FAILED)?;
    let mut row = json!({});
    for key in [
        "unitName",
        "mainLicence",
        "serviceLicence",
        "domain",
        "serviceName",
        "natureName",
        "updateRecordTime",
    ] {
        let value = obj.get(key).unwrap_or(&Value::Null);
        let empty = match value {
            Value::Null | Value::Bool(false) => true,
            Value::Number(n) => n.as_f64() == Some(0.0),
            Value::Array(a) => a.is_empty(),
            Value::Object(o) => o.is_empty(),
            _ => false,
        };
        row[key] = if empty {
            Value::String(String::new())
        } else {
            value.clone()
        };
    }
    Ok(row)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_fields_default_to_empty_strings() {
        assert_eq!(
            map_row(&json!({})).unwrap(),
            json!({
                "unitName":"", "mainLicence":"", "serviceLicence":"", "domain":"", "serviceName":"",
                "natureName":"", "updateRecordTime":""
            })
        );
        assert!(map_row(&Value::Null).is_err());
    }

    #[tokio::test]
    async fn concurrent_requests_respect_a_shared_minimum_interval() {
        let interval = Duration::from_millis(15);
        let upstream = Upstream::new(Config {
            min_interval: interval,
            ..Config::default()
        });
        let start = Instant::now();
        tokio::join!(
            upstream.throttle(),
            upstream.throttle(),
            upstream.throttle()
        );
        assert!(start.elapsed() >= interval * 2);
    }
}
