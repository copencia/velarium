#![allow(dead_code)]

use serde::{Deserialize, Serialize};
use velarium_ipc::{
    Capability, Command, CommandError, Dispatcher, Limits, Origin, Policy, SessionTable,
    SessionToken, WebViewId,
};

pub const APP: &str = "https://app.example";
pub const WEBVIEW: WebViewId = WebViewId(1);

pub struct Echo;
impl Command for Echo {
    const NAME: &'static str = "example.echo";
    const CAPABILITY: &'static str = "example.echo";
    type Request = EchoRequest;
    type Response = EchoResponse;
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EchoRequest {
    pub text: String,
}

#[derive(Serialize)]
pub struct EchoResponse {
    pub text: String,
}

pub struct Fail;
impl Command for Fail {
    const NAME: &'static str = "example.fail";
    const CAPABILITY: &'static str = "example.fail";
    type Request = Empty;
    type Response = Empty;
}

pub struct Secret;
impl Command for Secret {
    const NAME: &'static str = "example.secret";
    const CAPABILITY: &'static str = "example.secret";
    type Request = Empty;
    type Response = Empty;
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Empty {}

pub fn origin(s: &str) -> Origin {
    Origin::parse(s).unwrap()
}

pub fn cap(s: &str) -> Capability {
    Capability::new(s).unwrap()
}

/// The fixture described in contracts/ipc/v1/vectors.json.
pub fn fixture(limits: Limits) -> (Dispatcher, SessionTable, SessionToken) {
    let policy = Policy::new()
        .grant(origin(APP), cap("example.echo"))
        .grant(origin(APP), cap("example.fail"))
        .grant(
            origin(APP),
            Capability::builtin("velarium.runtime.info").unwrap(),
        );
    let mut dispatcher = Dispatcher::new(policy, limits);
    dispatcher
        .register::<Echo, _>(|_, req| Ok(EchoResponse { text: req.text }))
        .unwrap();
    dispatcher
        .register::<Fail, _>(|_, _| Err(CommandError::new("Example failure.")))
        .unwrap();
    dispatcher
        .register::<Secret, _>(|_, _| Ok(Empty {}))
        .unwrap();
    dispatcher.register_runtime_info().unwrap();
    let mut sessions = SessionTable::new();
    let token = sessions.open(WEBVIEW, origin(APP)).unwrap();
    (dispatcher, sessions, token)
}

pub fn request(token: &str, id: u64, cmd: &str, payload: &str) -> Vec<u8> {
    format!(r#"{{"v":1,"id":{id},"session":"{token}","cmd":"{cmd}","payload":{payload}}}"#)
        .into_bytes()
}

pub fn parse(response: &[u8]) -> serde_json::Value {
    serde_json::from_slice(response).expect("host responses are always JSON")
}

pub fn error_code(response: &[u8]) -> String {
    parse(response)["error"]["code"]
        .as_str()
        .expect("expected an error response")
        .to_owned()
}
