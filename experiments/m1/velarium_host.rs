/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */
// Adapted from Servo v0.8.0 components/servo/examples/winit_minimal.rs.
// Experimental direct embedding host; no native bridge.
use std::{cell::Cell, error::Error, rc::Rc};
use euclid::Scale;
use servo::{DevicePoint, InputEvent, Key, KeyState, KeyboardEvent, MouseButton,
    MouseButtonAction, MouseButtonEvent, MouseMoveEvent, NamedKey, RenderingContext,
    Servo, ServoBuilder, WebView, WebViewBuilder, WebViewDelegate, WindowRenderingContext};
use url::Url;
use winit::{application::ApplicationHandler, event::{ElementState, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy},
    keyboard::{Key as WinitKey, NamedKey as WinitNamedKey},
    raw_window_handle::{HasDisplayHandle, HasWindowHandle}, window::{Window, WindowId}};

#[derive(Debug)]
enum Event { Wake, Close }
#[derive(Clone)]
struct Waker(EventLoopProxy<Event>);
impl embedder_traits::EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn embedder_traits::EventLoopWaker> { Box::new(self.clone()) }
    fn wake(&self) { let _ = self.0.send_event(Event::Wake); }
}
struct Delegate {
    window: Rc<Window>,
    proxy: EventLoopProxy<Event>,
    painted: Cell<bool>,
}
impl WebViewDelegate for Delegate {
    fn notify_new_frame_ready(&self, _: WebView) {
        self.window.request_redraw();
    }
    fn notify_closed(&self, _: WebView) { let _ = self.proxy.send_event(Event::Close); }
}
struct State {
    // Field order matters: release WebView before Servo and GL before window.
    view: WebView,
    servo: Servo,
    context: Rc<WindowRenderingContext>,
    delegate: Rc<Delegate>,
    window: Rc<Window>,
    pointer: DevicePoint,
}
struct App {
    url: Url,
    waker: Waker,
    state: Option<State>,
}
impl ApplicationHandler<Event> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() { return; }
        let window = Rc::new(event_loop.create_window(
            Window::default_attributes().with_title("Velarium — experimental Servo host")
                .with_inner_size(winit::dpi::LogicalSize::new(900, 640))
        ).expect("create window"));
        let context = Rc::new(WindowRenderingContext::new(
            event_loop.display_handle().expect("display handle"),
            window.window_handle().expect("window handle"),
            window.inner_size()
        ).expect("create rendering context"));
        context.make_current().expect("make rendering context current");
        let servo = ServoBuilder::default().event_loop_waker(Box::new(self.waker.clone())).build();
        servo.setup_logging();
        let delegate = Rc::new(Delegate { window: window.clone(), proxy: self.waker.0.clone(), painted: Cell::new(false) });
        let view = WebViewBuilder::new(&servo, context.clone()).url(self.url.clone())
            .hidpi_scale_factor(Scale::new(window.scale_factor() as f32))
            .delegate(delegate.clone()).build();
        view.set_focused(true);
        self.state = Some(State { view, servo, context, delegate, window, pointer: DevicePoint::default() });
    }
    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Event) {
        match event {
            Event::Wake => if let Some(state) = &self.state { state.servo.spin_event_loop(); },
            Event::Close => { self.state.take(); event_loop.exit(); }
        }
    }
    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(state) = self.state.as_mut() else { return; };
        if state.window.id() != id { return; }
        state.servo.spin_event_loop();
        match event {
            WindowEvent::CloseRequested => { self.state.take(); event_loop.exit(); }
            WindowEvent::RedrawRequested => {
                if state.window.inner_size().width == 0 || state.window.inner_size().height == 0 { return; }
                state.view.paint();
                state.context.present();
                if !state.delegate.painted.replace(true) { println!("VELARIUM_FIRST_PAINT"); }
            }
            WindowEvent::Resized(size) if size.width > 0 && size.height > 0 => state.view.resize(size),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                state.view.set_hidpi_scale_factor(Scale::new(scale_factor as f32));
                let size = state.window.inner_size();
                if size.width > 0 && size.height > 0 { state.view.resize(size); }
            }
            WindowEvent::Focused(focused) => state.view.set_focused(focused),
            WindowEvent::CursorMoved { position, .. } => {
                state.pointer = DevicePoint::new(position.x as f32, position.y as f32);
                state.view.notify_input_event(InputEvent::MouseMove(MouseMoveEvent::new(state.pointer.into())));
            }
            WindowEvent::MouseInput { state: button_state, button, .. } => {
                use winit::event::MouseButton as Button;
                let button = match button { Button::Left => MouseButton::Primary, Button::Right => MouseButton::Secondary,
                    Button::Middle => MouseButton::Auxiliary, _ => return };
                let action = if button_state == ElementState::Pressed { MouseButtonAction::Down } else { MouseButtonAction::Up };
                state.view.notify_input_event(InputEvent::MouseButton(MouseButtonEvent::new(action, button, state.pointer.into())));
            }
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. } => {
                let key = match event.logical_key {
                    WinitKey::Character(s) => Key::Character(s.to_string()),
                    WinitKey::Named(WinitNamedKey::Enter) => Key::Named(NamedKey::Enter),
                    WinitKey::Named(WinitNamedKey::Backspace) => Key::Named(NamedKey::Backspace),
                    WinitKey::Named(WinitNamedKey::Tab) => Key::Named(NamedKey::Tab),
                    WinitKey::Named(WinitNamedKey::ArrowLeft) => Key::Named(NamedKey::ArrowLeft),
                    WinitKey::Named(WinitNamedKey::ArrowRight) => Key::Named(NamedKey::ArrowRight),
                    _ => return,
                };
                let key_state = if event.state == ElementState::Pressed { KeyState::Down } else { KeyState::Up };
                state.view.notify_input_event(InputEvent::Keyboard(KeyboardEvent::from_state_and_key(key_state, key)));
            }
            _ => {}
        }
    }
    fn exiting(&mut self, _: &ActiveEventLoop) { self.state.take(); }
}
fn main() -> Result<(), Box<dyn Error>> {
    rustls::crypto::aws_lc_rs::default_provider().install_default().expect("install crypto provider");
    let path = std::env::args_os().nth(1).ok_or("usage: velarium_host <local HTML file>")?;
    let path = std::fs::canonicalize(path)?;
    if !path.is_file() { return Err("expected a local file".into()); }
    let url = Url::from_file_path(path).map_err(|_| "invalid file URL")?;
    let event_loop = EventLoop::with_user_event().build()?;
    let mut app = App { url, waker: Waker(event_loop.create_proxy()), state: None };
    event_loop.run_app(&mut app)?;
    println!("VELARIUM_HOST_EXIT");
    Ok(())
}
