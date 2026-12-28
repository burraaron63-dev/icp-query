//! Preserve the original FastAPI request coercions and ordered validation errors.
use axum::{
    Json,
    body::Bytes,
    extract::{FromRequest, FromRequestParts, Request},
    http::{StatusCode, header, request::Parts},
};
use serde_json::{Value, json};

pub(crate) struct Query {
    pub search: String,
    pub options: Options,
}

pub(crate) struct Batch {
    pub searches: Vec<String>,
    pub options: Options,
}

pub(crate) struct InternalQuery {
    pub search: String,
    pub service_type: i64,
}

pub(crate) struct Options {
    pub service_type: i64,
    pub captcha_token: String,
    pub captcha_answer: String,
}

type Rejection = (StatusCode, Json<Value>);

fn invalid(detail: Vec<Value>) -> Rejection {
    (
        StatusCode::UNPROCESSABLE_ENTITY,
        Json(json!({"detail":detail})),
    )
}

// serde_json counts bytes per line. Python's JSONDecodeError.pos counts
// Unicode characters from the beginning of the request.
fn malformed(text: &str, error: serde_json::Error) -> Rejection {
    let start: usize = text
        .split_inclusive('\n')
        .take(error.line().saturating_sub(1))
        .map(str::len)
        .sum();
    let index = if error.is_eof() {
        text.len()
    } else {
        text.floor_char_boundary(start + error.column().saturating_sub(1))
    };
    let before = &text[..index];
    let mut pos = before.chars().count();
    let message = error.to_string();
    let reason = match message.split(" at line ").next().unwrap_or_default() {
        "expected ident" | "EOF while parsing a value" => {
            pos = before
                .trim_end_matches(|c: char| c.is_ascii_alphabetic())
                .chars()
                .count();
            "Expecting value"
        }
        "trailing comma" if text[index..].starts_with(']') => "Expecting value",
        "key must be a string" | "trailing comma" => {
            "Expecting property name enclosed in double quotes"
        }
        "EOF while parsing an object" if before.trim_end().ends_with(['{', ',']) => {
            "Expecting property name enclosed in double quotes"
        }
        "EOF while parsing a list" if before.trim_end().ends_with('[') => "Expecting value",
        "expected `:`" => "Expecting ':' delimiter",
        "EOF while parsing a list"
        | "EOF while parsing an object"
        | "expected `,` or `}`"
        | "expected `,` or `]`" => "Expecting ',' delimiter",
        "trailing characters" => "Extra data",
        "EOF while parsing a string" => {
            if let Some((prefix, _)) = before.rsplit_once('"') {
                pos = prefix.chars().count();
            }
            "Unterminated string starting at"
        }
        _ => "Expecting value",
    };
    invalid(vec![
        json!({"type":"json_invalid","loc":["body",pos],"msg":"JSON decode error","input":{},"ctx":{"error":reason}}),
    ])
}

async fn read_body<S: Send + Sync>(req: Request, state: &S) -> Result<Value, Rejection> {
    let is_json = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|h| h.to_str().ok())
        .is_some_and(|s| {
            let mime = s
                .split(';')
                .next()
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
            mime == "application/json"
                || (mime.starts_with("application/") && mime.ends_with("+json"))
        });
    let bad_body = |status| {
        (
            status,
            Json(json!({"detail":"There was an error parsing the body"})),
        )
    };
    let bytes = Bytes::from_request(req, state)
        .await
        .map_err(|e| bad_body(e.status()))?;
    let text = std::str::from_utf8(&bytes).map_err(|_| bad_body(StatusCode::BAD_REQUEST))?;
    let input = if text.is_empty() {
        Value::Null
    } else if is_json {
        serde_json::from_str(text).map_err(|e| malformed(text, e))?
    } else {
        Value::String(text.into())
    };
    match input {
        Value::Object(_) => Ok(input),
        Value::Null => Err(invalid(vec![
            json!({"type":"missing","loc":["body"],"msg":"Field required","input":null}),
        ])),
        _ => Err(invalid(vec![
            json!({"type":"model_attributes_type","loc":["body"],"msg":"Input should be a valid dictionary or object to extract fields from","input":input}),
        ])),
    }
}

fn string(value: &Value, loc: impl FnOnce() -> Value, errors: &mut Vec<Value>) -> String {
    if let Some(text) = value.as_str() {
        return text.to_owned();
    }
    errors.push(json!({"type":"string_type","loc":loc(),"msg":"Input should be a valid string","input":value}));
    String::new()
}

fn integer(input: &Value) -> Result<i64, (&'static str, &'static str)> {
    match input {
        Value::Bool(b) => Ok(i64::from(*b)),
        Value::Number(n) => {
            if let Some(value) = n.as_i64() {
                return Ok(value);
            }
            let f = n.as_f64().unwrap_or_default();
            if f.fract() == 0.0 {
                Ok(f as i64)
            } else {
                Err((
                    "int_from_float",
                    "Input should be a valid integer, got a number with a fractional part",
                ))
            }
        }
        Value::String(s) => {
            let s = s.trim();
            let s = match s.split_once('.') {
                Some((whole, fraction))
                    if !fraction.is_empty() && fraction.bytes().all(|b| b == b'0') =>
                {
                    whole
                }
                _ => s,
            };
            let digits = s.strip_prefix(['+', '-']).unwrap_or(s);
            if digits
                .split('_')
                .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
            {
                // Out-of-range integers are still integers, but unsupported as service types.
                return Ok(s.replace('_', "").parse().unwrap_or(i64::MAX));
            }
            Err((
                "int_parsing",
                "Input should be a valid integer, unable to parse string as an integer",
            ))
        }
        _ => Err(("int_type", "Input should be a valid integer")),
    }
}

fn options(body: &Value, mut errors: Vec<Value>) -> Result<Options, Rejection> {
    let mut service_type = 1;
    if let Some(input) = body.get("service_type") {
        match integer(input) {
            Ok(n) => service_type = n,
            Err((kind, msg)) => errors
                .push(json!({"type":kind,"loc":["body","service_type"],"msg":msg,"input":input})),
        }
    }
    let mut optional = |key: &str| {
        body.get(key)
            .map(|value| string(value, || json!(["body", key]), &mut errors))
            .unwrap_or_default()
    };
    let options = Options {
        service_type,
        captcha_token: optional("captcha_token"),
        captcha_answer: optional("captcha_answer"),
    };
    if errors.is_empty() {
        Ok(options)
    } else {
        Err(invalid(errors))
    }
}

impl<S: Send + Sync> FromRequestParts<S> for InternalQuery {
    type Rejection = Rejection;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Rejection> {
        // Starlette builds a multidict, so a repeated parameter keeps the last value.
        let mut search = None;
        let mut raw_service_type = None;
        for (key, value) in form_urlencoded::parse(parts.uri.query().unwrap_or_default().as_bytes())
        {
            match key.as_ref() {
                "search" => search = Some(value.into_owned()),
                "service_type" => raw_service_type = Some(value.into_owned()),
                _ => {}
            }
        }
        let mut errors = vec![];
        // FastAPI validates query parameters before the handler checks the key.
        let search = search.unwrap_or_else(|| {
            errors.push(json!({"type":"missing","loc":["query","search"],"msg":"Field required","input":null}));
            String::new()
        });
        let mut service_type = 1;
        if let Some(raw) = &raw_service_type {
            match integer(&Value::String(raw.clone())) {
                Ok(value) => service_type = value,
                Err((kind, msg)) => errors.push(
                    json!({"type":kind,"loc":["query","service_type"],"msg":msg,"input":raw}),
                ),
            }
        }
        if errors.is_empty() {
            Ok(Self {
                search,
                service_type,
            })
        } else {
            Err(invalid(errors))
        }
    }
}

impl<S: Send + Sync> FromRequest<S> for Query {
    type Rejection = Rejection;

    async fn from_request(req: Request, state: &S) -> Result<Self, Rejection> {
        let body = read_body(req, state).await?;
        let mut errors = vec![];
        let search = match body.get("search") {
            Some(value) => string(value, || json!(["body", "search"]), &mut errors),
            None => {
                errors.push(json!({"type":"missing","loc":["body","search"],"msg":"Field required","input":body}));
                String::new()
            }
        };
        Ok(Self {
            search,
            options: options(&body, errors)?,
        })
    }
}

impl<S: Send + Sync> FromRequest<S> for Batch {
    type Rejection = Rejection;

    async fn from_request(req: Request, state: &S) -> Result<Self, Rejection> {
        let body = read_body(req, state).await?;
        let mut errors = vec![];
        let mut searches = vec![];
        match body.get("searches") {
            Some(Value::Array(values)) => {
                for (i, value) in values.iter().enumerate() {
                    searches.push(string(value, || json!(["body","searches",i]), &mut errors));
                }
            }
            Some(value) => errors.push(json!({"type":"list_type","loc":["body","searches"],"msg":"Input should be a valid list","input":value})),
            None => errors.push(json!({"type":"missing","loc":["body","searches"],"msg":"Field required","input":body})),
        }
        Ok(Self {
            searches,
            options: options(&body, errors)?,
        })
    }
}
