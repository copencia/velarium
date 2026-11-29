//! Runs the shared protocol vectors in contracts/ipc/v1/vectors.json.

mod common;

use common::*;
use serde_json::Value;
use velarium_ipc::{Limits, WebViewId, PROTOCOL_VERSION};

fn vectors() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../contracts/ipc/v1/vectors.json"
    );
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn vectors_match_crate_protocol() {
    let v = vectors();
    assert_eq!(v["protocol"], PROTOCOL_VERSION);
    assert_eq!(v["fixture"]["origin"], APP);
    assert_eq!(v["fixture"]["webview"], WEBVIEW.0);
}

#[test]
fn request_vectors() {
    let (dispatcher, sessions, token) = fixture(Limits::DEFAULT);
    let v = vectors();
    let cases = v["requests"].as_array().unwrap();
    assert!(cases.len() >= 20);
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let input = case["request"]
            .as_str()
            .unwrap()
            .replace("${SESSION}", token.as_str());
        let out =
            parse(&dispatcher.dispatch(&sessions, WebViewId(1), &origin(APP), input.as_bytes()));
        let expect = &case["expect"];

        assert_eq!(out["v"], 1, "{name}: version");
        assert_eq!(out["id"], expect["id"], "{name}: id");
        if let Some(ok) = expect.get("ok") {
            assert_eq!(&out["ok"], ok, "{name}: {out}");
            assert!(out.get("error").is_none(), "{name}");
        } else if let Some(keys) = expect.get("ok_keys") {
            let obj = out["ok"]
                .as_object()
                .unwrap_or_else(|| panic!("{name}: {out}"));
            for key in keys.as_array().unwrap() {
                assert!(obj.contains_key(key.as_str().unwrap()), "{name}: {key}");
            }
        } else {
            assert_eq!(out["error"]["code"], expect["error"], "{name}: {out}");
            assert!(out.get("ok").is_none(), "{name}");
            if let Some(message) = expect.get("message") {
                assert_eq!(&out["error"]["message"], message, "{name}");
            }
        }
    }
}

/// Every response vector the SDK must accept as well-formed is one the host
/// can actually produce in shape.
#[test]
fn host_responses_have_exactly_the_documented_fields() {
    let (dispatcher, sessions, token) = fixture(Limits::DEFAULT);
    let ok = parse(&dispatcher.dispatch(
        &sessions,
        WEBVIEW,
        &origin(APP),
        &request(token.as_str(), 1, "example.echo", r#"{"text":"a"}"#),
    ));
    let mut keys: Vec<_> = ok.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    assert_eq!(keys, ["id", "ok", "v"]);

    let err = parse(&dispatcher.dispatch(&sessions, WEBVIEW, &origin(APP), b"nope"));
    let mut keys: Vec<_> = err.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    assert_eq!(keys, ["error", "id", "v"]);
    let mut keys: Vec<_> = err["error"].as_object().unwrap().keys().cloned().collect();
    keys.sort();
    assert_eq!(keys, ["code", "message"]);
}
