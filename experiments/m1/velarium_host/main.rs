/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */
// Adapted from Servo v0.8.0 components/servo/examples/winit_minimal.rs.
// Experimental direct embedding host; no native bridge or IPC.
//
// Stdout markers, consumed by scripts/servo-host-smoke.sh:
//   VELARIUM_FIRST_PAINT            first frame presented (may be blank)
//   VELARIUM_LOAD_COMPLETE          document and subresources loaded
//   VELARIUM_LAYOUT <json>          centre points of fixture controls, CSS px
//   VELARIUM_DOM <json>             fixture DOM state, read when the window closes
//   VELARIUM_HOST_EXIT              event loop returned after teardown

mod keyutils;

use std::cell::Cell;
use std::error::Error;
use std::rc::Rc;

use euclid::Scale;
use servo::{
    DevicePoint, InputEvent, JSValue, JavaScriptEvaluationError, LoadStatus, MouseButton,
    MouseButtonAction, MouseButtonEvent, MouseMoveEvent, RenderingContext, Servo, ServoBuilder,
    WebView, WebViewBuilder, WebViewDelegate, WheelDelta, WheelEvent, WheelMode,
    WindowRenderingContext,
};
use url::Url;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::keyboard::ModifiersState;
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use winit::window::{Window, WindowId};

/// Reads the fixture's observable state. Evaluated on close.
const DOM_REPORT: &str = "JSON.stringify({\
    count: document.querySelector('#count').textContent,\
    input: document.querySelector('#input').value,\
    size: document.querySelector('#size').textContent,\
    devicePixelRatio: devicePixelRatio})";

/// Centre points of the controls, so automation can click real coordinates.
const LAYOUT_REPORT: &str = "(() => {\
    const c = (s) => { const r = document.querySelector(s).getBoundingClientRect();\
      return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) }; };\
    return JSON.stringify({ increment: c('#increment'), input: c('#input'),\
      devicePixelRatio: devicePixelRatio });\
  })()";

#[derive(Debug)]
enum Event {
    Wake,
    Loaded,
    Exit,
}

#[derive(Clone)]
struct Waker(EventLoopProxy<Event>);

impl embedder_traits::EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn embedder_traits::EventLoopWaker> {
        Box::new(self.clone())
    }
    fn wake(&self) {
        let _ = self.0.send_event(Event::Wake);
    }
}

/// Delegate callbacks run inside Servo's event loop, so they only post events;
/// all calls back into Servo happen from the winit handlers.
struct Delegate {
    window: Rc<Window>,
    proxy: EventLoopProxy<Event>,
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
    fn notify_closed(&self, _: WebView) {
        let _ = self.proxy.send_event(Event::Exit);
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

struct App {
    url: Url,
    waker: Waker,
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
                        .with_inner_size(winit::dpi::LogicalSize::new(900, 640)),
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
        let servo = ServoBuilder::default()
            .event_loop_waker(Box::new(self.waker.clone()))
            .build();
        servo.setup_logging();
        let delegate = Rc::new(Delegate {
            window: window.clone(),
            proxy: self.waker.0.clone(),
        });
        let view = WebViewBuilder::new(&servo, context.clone())
            .url(self.url.clone())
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
        match event {
            Event::Wake => {
                if let Some(state) = &self.state {
                    state.servo.spin_event_loop();
                }
            }
            Event::Loaded => {
                if let Some(state) = &self.state {
                    println!("VELARIUM_LOAD_COMPLETE");
                    state
                        .view
                        .evaluate_javascript(LAYOUT_REPORT, |r| print_js("VELARIUM_LAYOUT", r));
                }
            }
            Event::Exit => self.shut_down(event_loop),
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
                if state.closing {
                    // Second request: the DOM report did not finish; exit anyway.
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
                state.view.notify_input_event(InputEvent::Wheel(WheelEvent::new(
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

fn main() -> Result<(), Box<dyn Error>> {
    rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .expect("install crypto provider");
    let path = std::env::args_os()
        .nth(1)
        .ok_or("usage: velarium_host <local HTML file>")?;
    let path = std::fs::canonicalize(path)?;
    if !path.is_file() {
        return Err("expected a local file".into());
    }
    let url = Url::from_file_path(path).map_err(|_| "invalid file URL")?;
    let event_loop = EventLoop::with_user_event().build()?;
    let mut app = App {
        url,
        waker: Waker(event_loop.create_proxy()),
        state: None,
    };
    event_loop.run_app(&mut app)?;
    println!("VELARIUM_HOST_EXIT");
    Ok(())
}
