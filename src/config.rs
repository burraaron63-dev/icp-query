use std::{env, str::FromStr, time::Duration};

pub(crate) const DEFAULT_BASE: &str = "https://hlwicpfwc.miit.gov.cn/icpproject_query/api";

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum ApiFormat {
    #[default]
    Condition,
    Typed,
}

pub struct Config {
    pub base: String,
    pub api_format: ApiFormat,
    pub api_token: Option<String>,
    /// Shared secret for the trusted server-to-server endpoint. None disables it.
    pub internal_key: Option<String>,
    pub timeout: Duration,
    pub retries: usize,
    pub proxy: Option<reqwest::Proxy>,
    pub min_interval: Duration,
    pub captcha_secret: Option<String>,
    pub captcha_ttl: u64,
    pub rate_limit: i64,
    pub rate_window: Duration,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            base: DEFAULT_BASE.into(),
            api_format: ApiFormat::default(),
            api_token: None,
            internal_key: None,
            timeout: Duration::from_secs(30),
            retries: 5,
            proxy: None,
            min_interval: Duration::ZERO,
            captcha_secret: None,
            captcha_ttl: 300,
            rate_limit: 10,
            rate_window: Duration::from_secs(60),
        }
    }
}

fn read<T: FromStr>(name: &str, default: T) -> Result<T, String> {
    match env::var(name) {
        Ok(value) => value.trim().parse().map_err(|_| format!("{name} 格式错误")),
        Err(env::VarError::NotPresent) => Ok(default),
        Err(_) => Err(format!("{name} 必须是 UTF-8")),
    }
}

fn seconds(name: &str, default: Duration) -> Result<Duration, String> {
    Duration::try_from_secs_f64(read(name, default.as_secs_f64())?)
        .map_err(|_| format!("{name} 必须是非负秒数"))
}

impl Config {
    pub(crate) fn source_url(&self) -> Result<reqwest::Url, &'static str> {
        if let Some(token) = self.api_token.as_deref()
            && (token.is_empty() || !token.bytes().all(|b| b.is_ascii_graphic()))
        {
            return Err("ICP_API_TOKEN 格式错误");
        }
        let url = reqwest::Url::parse(&self.base).map_err(|_| "ICP_BASE 格式错误")?;
        if url.as_str().trim_end_matches('/') == DEFAULT_BASE
            && (self.api_token.is_some() || self.api_format == ApiFormat::Typed)
        {
            return Err("使用自定义令牌或 typed 格式时需要单独指定 ICP_BASE");
        }
        if !matches!(url.scheme(), "http" | "https")
            || !url.has_host()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err("ICP_BASE 必须是 HTTP(S) 基础 URL");
        }
        if self.api_token.is_some()
            && url.scheme() != "https"
            && !matches!(url.host_str(), Some("127.0.0.1" | "[::1]" | "localhost"))
        {
            return Err("使用 ICP_API_TOKEN 访问远程数据源时 ICP_BASE 必须使用 HTTPS");
        }
        Ok(url)
    }

    pub fn from_env() -> Result<Self, String> {
        let defaults = Self::default();
        let base = read("ICP_BASE", defaults.base)?
            .trim_end_matches('/')
            .to_owned();
        let api_format = match read("ICP_API_FORMAT", String::new())?.as_str() {
            "" | "condition" => ApiFormat::Condition,
            "typed" => ApiFormat::Typed,
            _ => return Err("ICP_API_FORMAT 必须是 condition 或 typed".into()),
        };
        let api_token = read("ICP_API_TOKEN", String::new())?;
        let api_token = (!api_token.is_empty()).then_some(api_token);
        // The original reads this verbatim: unset or empty disables the endpoint.
        let internal_key = match env::var("ICP_INTERNAL_KEY") {
            Ok(key) if !key.is_empty() => Some(key),
            Ok(_) | Err(env::VarError::NotPresent) => None,
            Err(_) => return Err("ICP_INTERNAL_KEY 必须是 UTF-8".into()),
        };
        let proxies = read("ICP_PROXIES", String::new())?;
        let mut proxies = proxies.split(',').map(str::trim).filter(|s| !s.is_empty());
        let proxy = proxies
            .next()
            .map(reqwest::Proxy::all)
            .transpose()
            .map_err(|_| "ICP_PROXIES 格式错误")?;
        if proxies.next().is_some() {
            eprintln!("ICP_PROXIES 配置了多个地址，仅使用第一个固定代理");
        }
        let captcha_secret = match env::var("CAPTCHA_SECRET") {
            Ok(secret) if !secret.trim().is_empty() => Some(secret),
            Err(env::VarError::NotPresent) => None,
            _ => return Err("CAPTCHA_SECRET 不能为空且必须是 UTF-8".into()),
        };
        let config = Self {
            base,
            api_format,
            api_token,
            internal_key,
            timeout: seconds("ICP_TIMEOUT", defaults.timeout)?,
            retries: read("ICP_CAPTCHA_RETRIES", defaults.retries)?,
            proxy,
            min_interval: seconds("ICP_MIN_INTERVAL", defaults.min_interval)?,
            captcha_secret,
            captcha_ttl: read("CAPTCHA_TTL", defaults.captcha_ttl)?,
            rate_limit: read("RATE_LIMIT", defaults.rate_limit)?,
            rate_window: seconds("RATE_WINDOW", defaults.rate_window)?,
        };
        config.source_url()?;
        Ok(config)
    }
}
