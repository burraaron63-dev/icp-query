//! Wire-level expectations captured from the original FastAPI application.
use std::net::SocketAddr;

use icp_query::{Config, router};
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};
use tokio::net::TcpListener;

async fn serve() -> (Client, String) {
    let app = router(Config {
        base: "http://127.0.0.1:1".into(),
        rate_limit: 0,
        ..Config::default()
    });
    let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = tcp.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(tcp, app.into_make_service_with_connect_info::<SocketAddr>())
            .await
            .unwrap()
    });
    (
        Client::builder().no_proxy().build().unwrap(),
        format!("http://{address}/api"),
    )
}

#[tokio::test]
async fn preserves_error_order_and_invalid_input_values() {
    let (client, url) = serve().await;
    let input = json!({"service_type":"x", "captcha_token":false, "captcha_answer":null});
    let r = client
        .post(format!("{url}/query"))
        .json(&input)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        r.json::<Value>().await.unwrap(),
        json!({"detail":[
            {"type":"missing","loc":["body","search"],"msg":"Field required","input":input},
            {"type":"int_parsing","loc":["body","service_type"],"msg":"Input should be a valid integer, unable to parse string as an integer","input":"x"},
            {"type":"string_type","loc":["body","captcha_token"],"msg":"Input should be a valid string","input":false},
            {"type":"string_type","loc":["body","captcha_answer"],"msg":"Input should be a valid string","input":null}
        ]})
    );

    let r = client
        .post(format!("{url}/batch"))
        .json(&json!({"searches":["ok", 4, null],"service_type":1.5}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        r.json::<Value>().await.unwrap(),
        json!({"detail":[
            {"type":"string_type","loc":["body","searches",1],"msg":"Input should be a valid string","input":4},
            {"type":"string_type","loc":["body","searches",2],"msg":"Input should be a valid string","input":null},
            {"type":"int_from_float","loc":["body","service_type"],"msg":"Input should be a valid integer, got a number with a fractional part","input":1.5}
        ]})
    );
}

#[tokio::test]
async fn integer_coercion_and_unknown_fields_follow_pydantic() {
    let (client, url) = serve().await;
    for kind in [
        json!("6"),
        json!(" 7.00 "),
        json!(true),
        json!(false),
        json!(8.0),
    ] {
        let r = client
            .post(format!("{url}/query"))
            .json(&json!({"search":"x","service_type":kind,"extra":1}))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::OK);
        assert_eq!(
            r.json::<Value>().await.unwrap(),
            json!({"error":"验证码错误，请重试"})
        );
    }
}

#[tokio::test]
async fn empty_malformed_and_non_object_bodies_have_distinct_errors() {
    let (client, url) = serve().await;
    for (body, expected) in [
        (
            "",
            json!({"type":"missing","loc":["body"],"msg":"Field required","input":null}),
        ),
        (
            "null",
            json!({"type":"missing","loc":["body"],"msg":"Field required","input":null}),
        ),
        (
            "[]",
            json!({"type":"model_attributes_type","loc":["body"],"msg":"Input should be a valid dictionary or object to extract fields from","input":[]}),
        ),
        (
            "{",
            json!({"type":"json_invalid","loc":["body",1],"msg":"JSON decode error","input":{},"ctx":{"error":"Expecting property name enclosed in double quotes"}}),
        ),
        (
            "not json",
            json!({"type":"json_invalid","loc":["body",0],"msg":"JSON decode error","input":{},"ctx":{"error":"Expecting value"}}),
        ),
        (
            "{\"search\":\"域名\",\n\"extra\": }",
            json!({"type":"json_invalid","loc":["body",25],"msg":"JSON decode error","input":{},"ctx":{"error":"Expecting value"}}),
        ),
    ] {
        let r = client
            .post(format!("{url}/query"))
            .header("Content-Type", "application/json")
            .body(body)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            r.json::<Value>().await.unwrap(),
            json!({"detail":[expected]}),
            "{body:?}"
        );
    }
}

#[tokio::test]
async fn distinguishes_non_json_bodies_and_structured_json_media_types() {
    let (client, url) = serve().await;
    let body = r#"{"searches":"example.com"}"#;
    let r = client
        .post(format!("{url}/batch"))
        .body(body)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        r.json::<Value>().await.unwrap(),
        json!({"detail":[
            {"type":"model_attributes_type","loc":["body"],"msg":"Input should be a valid dictionary or object to extract fields from","input":body}
        ]})
    );
    let r = client
        .post(format!("{url}/batch"))
        .header("Content-Type", "application/ld+json; charset=UTF-8")
        .body(body)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        r.json::<Value>().await.unwrap(),
        json!({"detail":[
            {"type":"list_type","loc":["body","searches"],"msg":"Input should be a valid list","input":"example.com"}
        ]})
    );
}
