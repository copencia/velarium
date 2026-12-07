/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */
// Adapted from Servo v0.8.0 components/servo/examples/winit_minimal.rs.
// Experimental Velarium host: serves app directories at virtual origins and
// exposes the capability-scoped IPC bridge (ADR 0002, ADR 0003).
//
// Usage:
//   velarium-host --serve https://velarium.localhost=DIR [--serve ...]
//                 [--grant https://velarium.localhost=CAPABILITY ...]
//                 [--open https://velarium.localhost/index.html]
//
// Stdout markers, consumed by the smoke tests:
//   VELARIUM_FIRST_PAINT        first frame presented (may be blank)
//   VELARIUM_LOAD_COMPLETE      document and subresources loaded
//   VELARIUM_TITLE <title>      page title changed
//   VELARIUM_LAYOUT <json>      result of the page's velariumFixtureLayout(), if any
//   VELARIUM_DOM <json>         result of the page's velariumFixtureReport(), on close
//   VELARIUM_HOST_EXIT          event loop returned after teardown

mod app_origin;
mod bridge;
#[rustfmt::skip] // Vendored from servoshell; keep byte-identical.
mod keyutils;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::error::Error;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Mutex;

use app_origin::AppOrigins;
use bridge::{Bridge, BridgeCall, Endpoint};
use euclid::Scale;
use http::StatusCode;
use servo::protocol_handler::ProtocolRegistry;
use servo::{
    DevicePoint, EventLoopWaker, InputEvent, JSValue, JavaScriptEvaluationError, LoadStatus,
    MouseButton, MouseButtonAction, MouseButtonEvent, MouseMoveEvent, RenderingContext, Servo,
    ServoBuilder, WebResourceLoad, WebResourceResponse, WebView, WebViewBuilder, WebViewDelegate,
    WheelDelta, WheelEvent, WheelMode, WindowRenderingContext,
};
use url::Url;
use velarium_ipc::{
    Capability, Dispatcher, Limits, Origin, Policy, SessionTable, WebViewId as IpcWebViewId,
};
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::keyboard::ModifiersState;
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use winit::window::{Window, WindowId};

/// Calls the page's optional report hook. Evaluated on close.
const DOM_REPORT: &str = "(() => { try { return JSON.stringify(\
    typeof velariumFixtureReport === 'function' ? velariumFixtureReport() : null); }\
    catch (e) { return JSON.stringify({ error: String(e) }); } })()";

/// Calls the page's optional layout hook, so automation can click real
/// coordinates. Evaluated after load.
const LAYOUT_REPORT: &str = "(() => { try { return JSON.stringify(\
    typeof velariumFixtureLayout === 'function' ? velariumFixtureLayout() : null); }\
    catch (e) { return JSON.stringify({ error: String(e) }); } })()";

/// Returned when a call arrives without an eligible, attested origin.
const NO_SESSION: &[u8] = br#"{"v":1,"id":null,"error":{"code":"invalid_session","message":"The request session is not valid."}}"#;

#[derive(Debug)]
enum Event {
    Wake,
    Loaded,
    Title(String),
    Navigated(Url),
    Bridge(BridgeCall),
    Exit,
}

#[derive(Clone)]
struct Waker(EventLoopProxy<Event>);

impl EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(self.clone())
    }
    fn wake(&self) {
        let _ = self.0.send_event(Event::Wake);
    }
}

/// Delegate callbacks run inside Servo's event loop. They answer resource
/// loads directly (no call back into Servo) and post everything else.
struct Delegate {
    window: Rc<Window>,
    proxy: EventLoopProxy<Event>,
    apps: Rc<AppOrigins>,
}

impl WebViewDelegate for Delegate {
    fn notify_new_frame_ready(&self, _: WebView) {
        self.window.request_redraw();
    }
    fn notify_load_status_changed(&self, _: WebView, status: LoadStatus) {
        if status == LoadStatus::Complete {
            let _ = self.proxy.send_event(Event::Loaded);
        }
    }
    fn notify_page_title_changed(&self, _: WebView, title: Option<String>) {
        let _ = self
            .proxy
            .send_event(Event::Title(title.unwrap_or_default()));
    }
    fn notify_url_changed(&self, _: WebView, url: Url) {
        let _ = self.proxy.send_event(Event::Navigated(url));
    }
    fn notify_closed(&self, _: WebView) {
        let _ = self.proxy.send_event(Event::Exit);
    }
    fn load_web_resource(&self, _: WebView, load: WebResourceLoad) {
        let request = load.request();
        let url = request.url.as_url().clone();
        let Some(reply) = self.apps.respond(&url, &request.method) else {
            return; // Dropping `load` lets it proceed normally.
        };
        let mut intercepted = load.intercept(
            WebResourceResponse::new(url)
                .headers(reply.headers)
                .status_code(reply.status)
                .status_message(reply.status.canonical_reason().unwrap_or("").into()),
        );
        if !reply.body.is_empty() {
            intercepted.send_body_data(reply.body);
        }
        intercepted.finish();
    }
}

/// IPC state, owned by the event loop thread.
struct Ipc {
    dispatcher: Dispatcher,
    sessions: SessionTable,
    ids: HashMap<servo::WebViewId, IpcWebViewId>,
    /// Origin each webview's session was opened for.
    session_origins: HashMap<IpcWebViewId, Origin>,
}

impl Ipc {
    fn id(&mut self, webview: servo::WebViewId) -> IpcWebViewId {
        let next = IpcWebViewId(self.ids.len() as u64 + 1);
        *self.ids.entry(webview).or_insert(next)
    }

    fn handle(&mut self, view: &WebView, call: BridgeCall) {
        let origin = call.origin.as_deref().and_then(|o| Origin::parse(o).ok());
        let reply = match (call.webview, origin) {
            (Some(webview), Some(origin)) if webview == view.id() => {
                let id = self.id(webview);
                match call.endpoint {
                    Endpoint::Session => self.handshake(view, id, origin),
                    Endpoint::Call(message) => (
                        StatusCode::OK,
                        self.dispatcher
                            .dispatch(&self.sessions, id, &origin, &message),
                    ),
                }
            }
            _ => match call.endpoint {
                Endpoint::Session => (StatusCode::FORBIDDEN, Vec::new()),
                Endpoint::Call(_) => (StatusCode::OK, NO_SESSION.to_vec()),
            },
        };
        let _ = call.reply.send(reply);
    }

    /// Issues a token only to the webview's top-level document: the attested
    /// request origin must equal the origin of the webview's current URL.
    /// Opening revokes any previous session for the webview.
    fn handshake(
        &mut self,
        view: &WebView,
        id: IpcWebViewId,
        origin: Origin,
    ) -> (StatusCode, Vec<u8>) {
        let top = view.url().and_then(|u| Origin::from_url(u.as_str()).ok());
        if top.as_ref() != Some(&origin) {
            return (StatusCode::FORBIDDEN, Vec::new());
        }
        match self.sessions.open(id, origin.clone()) {
            Ok(token) => {
                self.session_origins.insert(id, origin);
                let body = format!(r#"{{"v":1,"session":"{}"}}"#, token.as_str());
                (StatusCode::OK, body.into_bytes())
            }
            Err(_) => (StatusCode::SERVICE_UNAVAILABLE, Vec::new()),
        }
    }

    /// A navigation to a different origin ends the session immediately. A
    /// same-origin navigation is ended when the new document handshakes.
    fn navigated(&mut self, view: &WebView, url: &Url) {
        let id = self.id(view.id());
        let new_origin = Origin::from_url(url.as_str()).ok();
        if self.session_origins.get(&id) != new_origin.as_ref() {
            self.sessions.close(id);
            self.session_origins.remove(&id);
        }
    }
}

struct State {
    // Field order is drop order: release the WebView before Servo, and the
    // rendering context before the window.
    view: WebView,
    servo: Servo,
    context: Rc<WindowRenderingContext>,
    _delegate: Rc<Delegate>,
    window: Rc<Window>,
    proxy: EventLoopProxy<Event>,
    pointer: DevicePoint,
    modifiers: ModifiersState,
    painted: Cell<bool>,
    closing: bool,
}

struct Config {
    apps: Rc<AppOrigins>,
    policy: Policy,
    open: Url,
    remote: bool,
    fullscreen: bool,
}

struct App {
    config: Config,
    waker: Waker,
    ipc: RefCell<Option<Ipc>>,
    state: Option<State>,
}

fn print_js(marker: &'static str, result: Result<JSValue, JavaScriptEvaluationError>) {
    match result {
        Ok(JSValue::String(json)) => println!("{marker} {json}"),
        other => println!("{marker}_ERROR {other:?}"),
    }
}

impl App {
    fn shut_down(&mut self, event_loop: &ActiveEventLoop) {
        self.state.take();
        event_loop.exit();
    }
}

impl ApplicationHandler<Event> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        let window = Rc::new(
            event_loop
                .create_window(
                    Window::default_attributes()
                        .with_title("Velarium — experimental Servo host")
                        .with_inner_size(winit::dpi::LogicalSize::new(900, 640))
                        .with_fullscreen(
                            self.config
                                .fullscreen
                                .then_some(winit::window::Fullscreen::Borderless(None)),
                        ),
                )
                .expect("create window"),
        );
        let context = Rc::new(
            WindowRenderingContext::new(
                event_loop.display_handle().expect("display handle"),
                window.window_handle().expect("window handle"),
                window.inner_size(),
            )
            .expect("create rendering context"),
        );
        context
            .make_current()
            .expect("make rendering context current");

        let limits = Limits::DEFAULT;
        let proxy = Mutex::new(self.waker.0.clone());
        let mut protocols = ProtocolRegistry::default();
        if !self.config.remote {
            protocols
                .register(
                    bridge::SCHEME,
                    Bridge::new(limits, move |call| {
                        proxy
                            .lock()
                            .map(|p| p.send_event(Event::Bridge(call)).is_ok())
                            .unwrap_or(false)
                    }),
                )
                .expect("register velarium: protocol");

            let mut dispatcher = Dispatcher::new(std::mem::take(&mut self.config.policy), limits);
            dispatcher
                .register_runtime_info()
                .expect("register runtime info");
            *self.ipc.borrow_mut() = Some(Ipc {
                dispatcher,
                sessions: SessionTable::new(),
                ids: HashMap::new(),
                session_origins: HashMap::new(),
            });
        }

        let servo = ServoBuilder::default()
            .event_loop_waker(Box::new(self.waker.clone()))
            .protocol_registry(protocols)
            .build();
        servo.setup_logging();
        let delegate = Rc::new(Delegate {
            window: window.clone(),
            proxy: self.waker.0.clone(),
            apps: self.config.apps.clone(),
        });
        let view = WebViewBuilder::new(&servo, context.clone())
            .url(self.config.open.clone())
            .hidpi_scale_factor(Scale::new(window.scale_factor() as f32))
            .delegate(delegate.clone())
            .build();
        view.set_focused(true);
        self.state = Some(State {
            view,
            servo,
            context,
            _delegate: delegate,
            window,
            proxy: self.waker.0.clone(),
            pointer: DevicePoint::default(),
            modifiers: ModifiersState::empty(),
            painted: Cell::new(false),
            closing: false,
        });
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Event) {
        if let Event::Exit = event {
            return self.shut_down(event_loop);
        }
        let Some(state) = &self.state else {
            // Answer bridge calls that race shutdown so fetches do not hang.
            if let Event::Bridge(call) = event {
                let _ = call
                    .reply
                    .send((StatusCode::SERVICE_UNAVAILABLE, Vec::new()));
            }
            return;
        };
        match event {
            Event::Wake => state.servo.spin_event_loop(),
            Event::Loaded => {
                println!("VELARIUM_LOAD_COMPLETE");
                if !self.config.remote {
                    state
                        .view
                        .evaluate_javascript(LAYOUT_REPORT, |r| print_js("VELARIUM_LAYOUT", r));
                }
            }
            Event::Title(title) => {
                if !self.config.remote {
                    println!("VELARIUM_TITLE {title}");
                }
            }
            Event::Navigated(url) => {
                if let Some(ipc) = self.ipc.borrow_mut().as_mut() {
                    ipc.navigated(&state.view, &url);
                }
            }
            Event::Bridge(call) => {
                if let Some(ipc) = self.ipc.borrow_mut().as_mut() {
                    ipc.handle(&state.view, call);
                }
            }
            Event::Exit => unreachable!(),
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(state) = self.state.as_mut() else {
            return;
        };
        if state.window.id() != id {
            return;
        }
        state.servo.spin_event_loop();
        match event {
            WindowEvent::CloseRequested => {
                if self.config.remote || state.closing {
                    // Second request: the report did not finish; exit anyway.
                    self.shut_down(event_loop);
                    return;
                }
                state.closing = true;
                let proxy = state.proxy.clone();
                state.view.evaluate_javascript(DOM_REPORT, move |r| {
                    print_js("VELARIUM_DOM", r);
                    let _ = proxy.send_event(Event::Exit);
                });
            }
            WindowEvent::Destroyed => self.shut_down(event_loop),
            WindowEvent::RedrawRequested => {
                let size = state.window.inner_size();
                if size.width == 0 || size.height == 0 {
                    return;
                }
                state.view.paint();
                state.context.present();
                if !state.painted.replace(true) {
                    println!("VELARIUM_FIRST_PAINT");
                }
            }
            WindowEvent::Resized(size) if size.width > 0 && size.height > 0 => {
                state.view.resize(size)
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                state
                    .view
                    .set_hidpi_scale_factor(Scale::new(scale_factor as f32));
                let size = state.window.inner_size();
                if size.width > 0 && size.height > 0 {
                    state.view.resize(size);
                }
            }
            WindowEvent::Focused(focused) => state.view.set_focused(focused),
            WindowEvent::ModifiersChanged(modifiers) => state.modifiers = modifiers.state(),
            WindowEvent::CursorMoved { position, .. } => {
                state.pointer = DevicePoint::new(position.x as f32, position.y as f32);
                state
                    .view
                    .notify_input_event(InputEvent::MouseMove(MouseMoveEvent::new(
                        state.pointer.into(),
                    )));
            }
            WindowEvent::MouseInput {
                state: button_state,
                button,
                ..
            } => {
                use winit::event::MouseButton as WinitButton;
                let button = match button {
                    WinitButton::Left => MouseButton::Primary,
                    WinitButton::Right => MouseButton::Secondary,
                    WinitButton::Middle => MouseButton::Auxiliary,
                    WinitButton::Back => MouseButton::Back,
                    WinitButton::Forward => MouseButton::Forward,
                    WinitButton::Other(value) => MouseButton::Other(value),
                };
                let action = match button_state {
                    ElementState::Pressed => MouseButtonAction::Down,
                    ElementState::Released => MouseButtonAction::Up,
                };
                state
                    .view
                    .notify_input_event(InputEvent::MouseButton(MouseButtonEvent::new(
                        action,
                        button,
                        state.pointer.into(),
                    )));
            }
            WindowEvent::MouseWheel { delta, .. } => {
                // Line scaling matches the upstream winit_minimal example.
                let (x, y, mode) = match delta {
                    MouseScrollDelta::LineDelta(dx, dy) => {
                        ((dx * 76.0) as f64, (dy * 76.0) as f64, WheelMode::DeltaLine)
                    }
                    MouseScrollDelta::PixelDelta(d) => (d.x, d.y, WheelMode::DeltaPixel),
                };
                state
                    .view
                    .notify_input_event(InputEvent::Wheel(WheelEvent::new(
                        WheelDelta { x, y, z: 0.0, mode },
                        state.pointer.into(),
                    )));
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic: false,
                ..
            } => {
                let event = keyutils::keyboard_event_from_winit(&event, state.modifiers);
                state.view.notify_input_event(InputEvent::Keyboard(event));
            }
            _ => {}
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.state.take();
    }
}

const USAGE: &str = "usage: velarium-host --serve ORIGIN=DIR [--serve ORIGIN=DIR ...] \
    [--grant ORIGIN=CAPABILITY ...] [--open URL] [--fullscreen]\n\
    ORIGIN must be https://velarium.localhost or https://<name>.velarium.localhost.\n\
    --open defaults to the first served origin; it must be on a served origin.\n    Experimental: --remote HTTP_OR_HTTPS_URL [--fullscreen] (no local mounts or native IPC).";

fn split_pair(value: Option<String>) -> Result<(String, String), String> {
    let value = value.ok_or(USAGE)?;
    let (left, right) = value.split_once('=').ok_or(USAGE)?;
    Ok((left.to_owned(), right.to_owned()))
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Config, String> {
    let mut apps = AppOrigins::default();
    let mut first = None;
    let mut policy = Policy::new();
    let mut open = None;
    let mut remote = None;
    let mut fullscreen = false;
    let mut grants = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--serve" => {
                let (origin, dir) = split_pair(args.next())?;
                let origin = Origin::parse(&origin).map_err(|e| format!("{origin}: {e}"))?;
                apps.mount(origin.clone(), &PathBuf::from(dir))?;
                first.get_or_insert(origin);
            }
            "--grant" => {
                grants = true;
                let (origin, capability) = split_pair(args.next())?;
                let origin = Origin::parse(&origin).map_err(|e| format!("{origin}: {e}"))?;
                let capability = Capability::new(&capability)
                    .or_else(|_| Capability::builtin(&capability))
                    .map_err(|e| format!("{capability}: {e}"))?;
                policy = policy.grant(origin, capability);
            }
            "--open" => open = Some(args.next().ok_or(USAGE)?),
            "--fullscreen" => fullscreen = true,
            "--remote" => {
                if remote.is_some() {
                    return Err("duplicate --remote".into());
                }
                remote = Some(args.next().ok_or(USAGE)?);
            }
            "-h" | "--help" => return Err(USAGE.into()),
            other => return Err(format!("unknown argument {other}\n{USAGE}")),
        }
    }
    if let Some(remote) = remote {
        if first.is_some() || grants || open.is_some() {
            return Err("--remote cannot be combined with --serve, --grant or --open".into());
        }
        let url = Url::parse(&remote).map_err(|_| "invalid remote URL")?;
        if !matches!(url.scheme(), "http" | "https")
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.host_str().is_some_and(|host| {
                let host = host.trim_end_matches('.');
                host == "velarium.localhost" || host.ends_with(".velarium.localhost")
            })
        {
            return Err(
                "remote URL must use HTTP or HTTPS with no credentials or virtual app origin"
                    .into(),
            );
        }
        return Ok(Config {
            apps: Rc::new(apps),
            policy,
            open: url,
            remote: true,
            fullscreen,
        });
    }
    let first = first.ok_or(USAGE)?;
    let open = match open {
        Some(url) => Url::parse(&url).map_err(|e| format!("{url}: {e}"))?,
        None => Url::parse(&format!("{first}/")).expect("served origin is a valid URL"),
    };
    let open_origin = Origin::from_url(open.as_str()).map_err(|e| format!("{open}: {e}"))?;
    if !apps.is_mounted(&open_origin) {
        return Err(format!("--open {open} is not on a served origin"));
    }
    Ok(Config {
        apps: Rc::new(apps),
        policy,
        open,
        remote: false,
        fullscreen,
    })
}

fn main() -> Result<(), Box<dyn Error>> {
    if std::env::args().len() == 2 && std::env::args().nth(1).as_deref() == Some("--version") {
        println!(
            "velarium-host {} (Servo 0.8.0; {})",
            env!("CARGO_PKG_VERSION"),
            option_env!("VELARIUM_BUILD_REVISION").unwrap_or("unknown revision")
        );
        return Ok(());
    }
    let config = match parse_args(std::env::args().skip(1)) {
        Ok(config) => config,
        Err(message) => {
            eprintln!("{message}");
            std::process::exit(2);
        }
    };
    rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .expect("install crypto provider");
    let event_loop = EventLoop::with_user_event().build()?;
    let mut app = App {
        config,
        waker: Waker(event_loop.create_proxy()),
        ipc: RefCell::new(None),
        state: None,
    };
    event_loop.run_app(&mut app)?;
    println!("VELARIUM_HOST_EXIT");
    Ok(())
}

#[cfg(test)]
mod remote_tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Config, String> {
        parse_args(args.iter().map(|s| (*s).to_owned()))
    }

    #[test]
    fn remote_accepts_http_and_https() {
        let config = parse(&["--remote", "https://example.com/app"]).unwrap();
        assert!(config.remote);
        assert!(!config.fullscreen);
        assert_eq!(config.open.as_str(), "https://example.com/app");
        let config = parse(&["--remote", "http://192.168.1.10:3000/"]).unwrap();
        assert!(config.remote);
        assert_eq!(config.open.as_str(), "http://192.168.1.10:3000/");
        for url in [
            "ftp://example.com/",
            "file:///etc/passwd",
            "https://user:secret@example.com/",
            "http://velarium.localhost/",
            "https://velarium.localhost/",
            "https://test.velarium.localhost:8443/",
            "https://velarium.localhost./",
        ] {
            assert!(parse(&["--remote", url]).is_err());
        }
    }

    #[test]
    fn fullscreen_is_opt_in() {
        let config = parse(&["--remote", "https://example.com", "--fullscreen"]).unwrap();
        assert!(config.fullscreen);
    }

    #[test]
    fn remote_rejects_local_options() {
        assert!(parse(&[
            "--remote",
            "https://example.com",
            "--open",
            "https://example.com"
        ])
        .is_err());
        assert!(parse(&[
            "--remote",
            "https://example.com",
            "--remote",
            "https://example.org"
        ])
        .is_err());
        assert!(parse(&[
            "--remote",
            "https://example.com",
            "--grant",
            "https://velarium.localhost=runtime.info"
        ])
        .is_err());
    }
}
