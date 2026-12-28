use std::process::{Command, Stdio};

use icp_query::{ApiFormat, Config};

#[test]
fn standalone_defaults_use_the_original_website_without_a_provider() {
    let config = Config::default();
    assert_eq!(
        config.base,
        "https://hlwicpfwc.miit.gov.cn/icpproject_query/api"
    );
    assert!(matches!(config.api_format, ApiFormat::Condition));
    assert!(config.api_token.is_none());
    assert!(config.proxy.is_none());
}

#[tokio::test]
async fn standalone_binary_serves_the_original_page_from_an_empty_directory() {
    use std::io::{BufRead, BufReader};
    let dir = std::env::temp_dir().join(format!("icp-standalone-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_icp-query"))
        .env_clear()
        .current_dir(&dir)
        .args(["--port", "0"])
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stderr.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let result = if let Some(url) = line.trim().strip_prefix("ICP 备案查询 http://127.0.0.1:") {
        reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap()
            .get(format!("http://127.0.0.1:{url}/"))
            .timeout(std::time::Duration::from_secs(3))
            .send()
            .await
            .ok()
    } else {
        None
    };
    let body = match result {
        Some(response) => response.text().await.ok(),
        None => None,
    };
    let _ = child.kill();
    child.wait().unwrap();
    std::fs::remove_dir(dir).unwrap();
    assert_eq!(
        body.as_deref(),
        Some(include_str!("../index.html")),
        "{line}"
    );
}

#[test]
fn optional_provider_settings_never_fall_back_to_the_public_site() {
    for (key, value) in [
        ("ICP_API_TOKEN", "private-test"),
        ("ICP_API_FORMAT", "typed"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_icp-query"))
            .env_clear()
            .env(key, value)
            .args(["--host", "invalid host"])
            .output()
            .unwrap();
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success());
        assert!(error.contains("ICP_BASE"), "{error}");
        assert!(!error.contains("private-test"));
    }
}

#[test]
fn rejects_invalid_options_before_listening() {
    for (key, value) in [
        ("ICP_BASE", "not a URL"),
        ("ICP_API_FORMAT", "bad"),
        ("ICP_API_TOKEN", "unexpected\nheader"),
        ("ICP_TIMEOUT", "-1"),
        ("ICP_MIN_INTERVAL", "NaN"),
        ("RATE_LIMIT", "x"),
        ("CAPTCHA_SECRET", " "),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_icp-query"))
            .env_clear()
            .env(key, value)
            .args(["--port", "0", "--host", "invalid host"])
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains(key));
    }
}

#[test]
fn rejects_plain_http_when_sending_a_remote_bearer_token() {
    let output = Command::new(env!("CARGO_BIN_EXE_icp-query"))
        .env_clear()
        .env("ICP_BASE", "http://registry.example.org")
        .env("ICP_API_TOKEN", "test-secret")
        .args(["--host", "invalid host"])
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    assert!(error.contains("HTTPS"));
    assert!(!error.contains("test-secret"));
}

#[test]
fn help_describes_the_default_address() {
    let output = Command::new(env!("CARGO_BIN_EXE_icp-query"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("--host 127.0.0.1] [--port 8000"));
}
