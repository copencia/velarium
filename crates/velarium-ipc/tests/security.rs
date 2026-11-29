//! Negative tests for the renderer-compromise threat model.

mod common;

use common::*;
use serde::{Deserialize, Serialize};
use velarium_ipc::{
    Command, Dispatcher, Limits, NameError, Policy, RegistrationError, SessionTable, WebViewId,
};

#[test]
fn empty_policy_denies_every_command_including_builtins() {
    let mut dispatcher = Dispatcher::new(Policy::new(), Limits::DEFAULT);
    dispatcher
        .register::<Echo, _>(|_, req| Ok(EchoResponse { text: req.text }))
        .unwrap();
    dispatcher.register_runtime_info().unwrap();
    let mut sessions = SessionTable::new();
    let token = sessions.open(WEBVIEW, origin(APP)).unwrap();
    for (cmd, payload) in [
        ("example.echo", r#"{"text":"x"}"#),
        ("velarium.runtime.info", "{}"),
    ] {
        let out = dispatcher.dispatch(
            &sessions,
            WEBVIEW,
            &origin(APP),
            &request(token.as_str(), 1, cmd, payload),
        );
        assert_eq!(error_code(&out), "not_permitted", "{cmd}");
    }
}

#[test]
fn grants_do_not_leak_to_other_origins() {
    let (dispatcher, mut sessions, _) = fixture(Limits::DEFAULT);
    // A second webview legitimately showing another origin, with its own session.
    let other = WebViewId(2);
    let evil = origin("https://evil.example");
    let token = sessions.open(other, evil.clone()).unwrap();
    let out = dispatcher.dispatch(
        &sessions,
        other,
        &evil,
        &request(token.as_str(), 1, "example.echo", r#"{"text":"x"}"#),
    );
    assert_eq!(error_code(&out), "not_permitted");
}

#[test]
fn token_is_bound_to_its_webview() {
    let (dispatcher, mut sessions, app_token) = fixture(Limits::DEFAULT);
    let other = WebViewId(2);
    sessions.open(other, origin(APP)).unwrap();
    // Same origin, but a token stolen from webview 1 is not valid in webview 2.
    let out = dispatcher.dispatch(
        &sessions,
        other,
        &origin(APP),
        &request(app_token.as_str(), 1, "example.echo", r#"{"text":"x"}"#),
    );
    assert_eq!(error_code(&out), "invalid_session");
}

#[test]
fn token_is_bound_to_the_attested_origin() {
    // The webview navigated to another origin but the host has not yet
    // reopened the session; the old token must not authorize the new document.
    let (dispatcher, sessions, token) = fixture(Limits::DEFAULT);
    let out = dispatcher.dispatch(
        &sessions,
        WEBVIEW,
        &origin("https://evil.example"),
        &request(token.as_str(), 1, "example.echo", r#"{"text":"x"}"#),
    );
    assert_eq!(error_code(&out), "invalid_session");
}

#[test]
fn navigation_revokes_tokens() {
    let (dispatcher, mut sessions, old) = fixture(Limits::DEFAULT);
    let new = sessions.open(WEBVIEW, origin(APP)).unwrap();
    let msg = |t: &str| request(t, 1, "example.echo", r#"{"text":"x"}"#);
    assert_eq!(
        error_code(&dispatcher.dispatch(&sessions, WEBVIEW, &origin(APP), &msg(old.as_str()))),
        "invalid_session"
    );
    assert!(
        parse(&dispatcher.dispatch(&sessions, WEBVIEW, &origin(APP), &msg(new.as_str())))["ok"]
            .is_object()
    );
    sessions.close(WEBVIEW);
    assert_eq!(
        error_code(&dispatcher.dispatch(&sessions, WEBVIEW, &origin(APP), &msg(new.as_str()))),
        "invalid_session"
    );
}

#[test]
fn session_is_checked_before_command_lookup() {
    // Without a valid session a caller learns nothing about commands.
    let (dispatcher, sessions, _) = fixture(Limits::DEFAULT);
    for cmd in ["example.echo", "example.missing", "shell.exec"] {
        let out = dispatcher.dispatch(
            &sessions,
            WEBVIEW,
            &origin(APP),
            &request("bad", 1, cmd, "{}"),
        );
        assert_eq!(error_code(&out), "invalid_session", "{cmd}");
    }
}

#[test]
fn oversized_messages_are_rejected_before_parsing() {
    let limits = Limits {
        max_message_bytes: 256,
        ..Limits::DEFAULT
    };
    let (dispatcher, sessions, token) = fixture(limits);
    let text = "a".repeat(300);
    let out = dispatcher.dispatch(
        &sessions,
        WEBVIEW,
        &origin(APP),
        &request(
            token.as_str(),
            1,
            "example.echo",
            &format!(r#"{{"text":"{text}"}}"#),
        ),
    );
    let out = parse(&out);
    assert_eq!(out["error"]["code"], "message_too_large");
    // The id is not recovered from a message that was never parsed.
    assert!(out["id"].is_null());
}

#[test]
fn deeply_nested_messages_are_rejected() {
    let (dispatcher, sessions, token) = fixture(Limits::DEFAULT);
    let depth = 10_000;
    let payload = format!("{}{}", "[".repeat(depth), "]".repeat(depth));
    let out = dispatcher.dispatch(
        &sessions,
        WEBVIEW,
        &origin(APP),
        &request(token.as_str(), 1, "example.echo", &payload),
    );
    assert_eq!(error_code(&out), "message_too_large");
}

#[test]
fn nesting_at_the_limit_reaches_payload_validation() {
    let limits = Limits {
        max_depth: 4,
        ..Limits::DEFAULT
    };
    let (dispatcher, sessions, token) = fixture(limits);
    // envelope(1) + payload(2) + 2 more = 4
    let ok = request(token.as_str(), 1, "example.echo", r#"{"text":[[1]]}"#);
    assert_eq!(
        error_code(&dispatcher.dispatch(&sessions, WEBVIEW, &origin(APP), &ok)),
        "invalid_payload"
    );
    let deep = request(token.as_str(), 1, "example.echo", r#"{"text":[[[1]]]}"#);
    assert_eq!(
        error_code(&dispatcher.dispatch(&sessions, WEBVIEW, &origin(APP), &deep)),
        "message_too_large"
    );
}

#[test]
fn oversized_responses_become_internal_errors() {
    let limits = Limits {
        max_message_bytes: 128,
        ..Limits::DEFAULT
    };
    let mut dispatcher =
        Dispatcher::new(Policy::new().grant(origin(APP), cap("example.big")), limits);
    struct Big;
    impl Command for Big {
        const NAME: &'static str = "example.big";
        const CAPABILITY: &'static str = "example.big";
        type Request = Empty;
        type Response = String;
    }
    dispatcher
        .register::<Big, _>(|_, _| Ok("x".repeat(1000)))
        .unwrap();
    let mut sessions = SessionTable::new();
    let token = sessions.open(WEBVIEW, origin(APP)).unwrap();
    let out = dispatcher.dispatch(
        &sessions,
        WEBVIEW,
        &origin(APP),
        &request(token.as_str(), 1, "example.big", "{}"),
    );
    assert_eq!(error_code(&out), "internal");
    assert!(out.len() <= 128);
}

#[test]
fn handler_panics_are_contained_and_not_leaked() {
    let mut dispatcher = Dispatcher::new(
        Policy::new().grant(origin(APP), cap("example.panic")),
        Limits::DEFAULT,
    );
    struct Panic;
    impl Command for Panic {
        const NAME: &'static str = "example.panic";
        const CAPABILITY: &'static str = "example.panic";
        type Request = Empty;
        type Response = Empty;
    }
    dispatcher
        .register::<Panic, _>(|_, _| panic!("secret internal detail C:\\keys"))
        .unwrap();
    let mut sessions = SessionTable::new();
    let token = sessions.open(WEBVIEW, origin(APP)).unwrap();
    let out = dispatcher.dispatch(
        &sessions,
        WEBVIEW,
        &origin(APP),
        &request(token.as_str(), 1, "example.panic", "{}"),
    );
    assert_eq!(error_code(&out), "internal");
    assert!(!String::from_utf8_lossy(&out).contains("secret"));
}

#[test]
fn handler_error_messages_are_bounded() {
    let mut dispatcher = Dispatcher::new(
        Policy::new().grant(origin(APP), cap("example.fail")),
        Limits::DEFAULT,
    );
    dispatcher
        .register::<Fail, _>(|_, _| Err(velarium_ipc::CommandError::new("é".repeat(10_000))))
        .unwrap();
    let mut sessions = SessionTable::new();
    let token = sessions.open(WEBVIEW, origin(APP)).unwrap();
    let out = parse(&dispatcher.dispatch(
        &sessions,
        WEBVIEW,
        &origin(APP),
        &request(token.as_str(), 1, "example.fail", "{}"),
    ));
    assert_eq!(
        out["error"]["message"].as_str().unwrap().chars().count(),
        256
    );
}

#[test]
fn handlers_receive_the_attested_caller() {
    let mut dispatcher = Dispatcher::new(
        Policy::new().grant(origin(APP), cap("example.whoami")),
        Limits::DEFAULT,
    );
    struct WhoAmI;
    impl Command for WhoAmI {
        const NAME: &'static str = "example.whoami";
        const CAPABILITY: &'static str = "example.whoami";
        type Request = Empty;
        type Response = Caller;
    }
    #[derive(Serialize, Deserialize)]
    struct Caller {
        webview: u64,
        origin: String,
    }
    dispatcher
        .register::<WhoAmI, _>(|ctx, _| {
            Ok(Caller {
                webview: ctx.webview.0,
                origin: ctx.origin.to_string(),
            })
        })
        .unwrap();
    let mut sessions = SessionTable::new();
    let token = sessions.open(WEBVIEW, origin(APP)).unwrap();
    let out = parse(&dispatcher.dispatch(
        &sessions,
        WEBVIEW,
        &origin(APP),
        &request(token.as_str(), 1, "example.whoami", "{}"),
    ));
    assert_eq!(out["ok"]["webview"], 1);
    assert_eq!(out["ok"]["origin"], APP);
}

macro_rules! command {
    ($ty:ident, $name:literal, $cap:literal) => {
        struct $ty;
        impl Command for $ty {
            const NAME: &'static str = $name;
            const CAPABILITY: &'static str = $cap;
            type Request = Empty;
            type Response = Empty;
        }
    };
}

#[test]
fn prohibited_and_reserved_commands_cannot_be_registered() {
    command!(Shell, "shell.exec", "app.anything");
    command!(Fs, "fs.read", "app.anything");
    command!(Usb, "usb.claim", "app.anything");
    command!(Spoof, "velarium.runtime.info", "app.anything");
    command!(ShellCap, "app.run", "shell.exec");
    command!(Bad, "App.Run", "app.run");
    command!(One, "run", "app.run");

    let mut d = Dispatcher::new(Policy::new(), Limits::DEFAULT);
    let ok = |_: &velarium_ipc::CallContext, _: Empty| Ok(Empty {});
    assert_eq!(
        d.register::<Shell, _>(ok),
        Err(RegistrationError::InvalidName(NameError::Prohibited))
    );
    assert_eq!(
        d.register::<Fs, _>(ok),
        Err(RegistrationError::InvalidName(NameError::Prohibited))
    );
    assert_eq!(
        d.register::<Usb, _>(ok),
        Err(RegistrationError::InvalidName(NameError::Prohibited))
    );
    assert_eq!(
        d.register::<Spoof, _>(ok),
        Err(RegistrationError::InvalidName(NameError::Reserved))
    );
    assert_eq!(
        d.register::<ShellCap, _>(ok),
        Err(RegistrationError::InvalidCapability(NameError::Prohibited))
    );
    assert_eq!(
        d.register::<Bad, _>(ok),
        Err(RegistrationError::InvalidName(NameError::Malformed))
    );
    assert_eq!(
        d.register::<One, _>(ok),
        Err(RegistrationError::InvalidName(NameError::Malformed))
    );
}

#[test]
fn duplicate_registration_is_refused() {
    let (mut dispatcher, _, _) = fixture(Limits::DEFAULT);
    assert_eq!(
        dispatcher.register::<Echo, _>(|_, r| Ok(EchoResponse { text: r.text })),
        Err(RegistrationError::Duplicate)
    );
    assert_eq!(
        dispatcher.register_runtime_info(),
        Err(RegistrationError::Duplicate)
    );
}

#[test]
fn arbitrary_bytes_never_panic_and_always_yield_json() {
    let (dispatcher, sessions, token) = fixture(Limits::DEFAULT);
    let valid = request(token.as_str(), 1, "example.echo", r#"{"text":"x"}"#);
    // Every prefix and every single-byte corruption of a valid request.
    let mut inputs: Vec<Vec<u8>> = (0..valid.len()).map(|n| valid[..n].to_vec()).collect();
    for i in 0..valid.len() {
        for b in [0u8, b'"', b'\\', b'{', b'}', 0xff] {
            let mut v = valid.clone();
            v[i] = b;
            inputs.push(v);
        }
    }
    inputs.push(vec![0xff; 64]);
    inputs.push(b"\xef\xbb\xbf{}".to_vec());
    for input in inputs {
        let out = dispatcher.dispatch(&sessions, WEBVIEW, &origin(APP), &input);
        let out = parse(&out);
        assert_eq!(out["v"], 1);
        assert!(out.get("ok").is_some() ^ out.get("error").is_some());
    }
}

#[test]
fn reopening_a_session_never_leaves_the_old_token_valid() {
    let (dispatcher, mut sessions, old) = fixture(Limits::DEFAULT);
    // open() revokes before generating, so even a failed reopen fails closed.
    let _ = sessions.open(WEBVIEW, origin("https://other.example"));
    let out = dispatcher.dispatch(
        &sessions,
        WEBVIEW,
        &origin(APP),
        &request(old.as_str(), 1, "example.echo", r#"{"text":"x"}"#),
    );
    assert_eq!(error_code(&out), "invalid_session");
}
