// SPDX-License-Identifier: MIT OR Apache-2.0
//! The `velarium:` protocol, the page-to-host IPC channel (ADR 0003).
//!
//! The handler runs on Servo's network thread. It takes the caller's origin
//! and webview from Servo's own fetch request, never from the message, and
//! forwards the call to the host event loop, where the `velarium-ipc`
//! dispatcher decides. Two endpoints, both `GET`:
//!
//! - `velarium://host/session` returns a session token, but only to the
//!   webview's top-level document.
//! - `velarium://host/call/<base64url request envelope>` returns the
//!   dispatcher's response envelope.
//!
//! The envelope travels in the URL because a protocol handler would have to
//! pull a request body through Servo's chunked body stream. The size bound
//! is the same as the dispatcher's.

use std::future::{ready, Future};
use std::pin::Pin;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use http::{HeaderValue, Method, StatusCode};
use net_traits::request::Origin as RequestOrigin;
use servo::protocol_handler::{
    DoneChannel, FetchContext, HttpStatus, NetworkError, ProtocolHandler, Request,
    ResourceFetchTiming, Response, ResponseBody,
};
use servo::WebViewId as ServoWebViewId;
use tokio::sync::oneshot;
use url::Url;
use velarium_ipc::Limits;

pub const SCHEME: &str = "velarium";

#[derive(Debug, PartialEq, Eq)]
pub enum Endpoint {
    Session,
    Call(Vec<u8>),
}

/// A call attested by Servo, delivered to the host event loop.
#[derive(Debug)]
pub struct BridgeCall {
    pub webview: Option<ServoWebViewId>,
    /// Serialized origin of the initiating document, if it is a tuple origin.
    pub origin: Option<String>,
    pub endpoint: Endpoint,
    pub reply: oneshot::Sender<(StatusCode, Vec<u8>)>,
}

type Deliver = Box<dyn Fn(BridgeCall) -> bool + Send + Sync>;

pub struct Bridge {
    deliver: Deliver,
    max_message_bytes: usize,
}

impl Bridge {
    /// `deliver` hands the call to the host event loop and returns false if
    /// the loop has gone away.
    pub fn new(
        limits: Limits,
        deliver: impl Fn(BridgeCall) -> bool + Send + Sync + 'static,
    ) -> Self {
        Bridge {
            deliver: Box::new(deliver),
            max_message_bytes: limits.max_message_bytes,
        }
    }
}

/// Parses a bridge URL. Errors are HTTP statuses returned to the page.
pub fn parse_endpoint(
    url: &Url,
    method: &Method,
    max_message_bytes: usize,
) -> Result<Endpoint, StatusCode> {
    if url.scheme() != SCHEME || url.host_str() != Some("host") {
        return Err(StatusCode::NOT_FOUND);
    }
    if method != Method::GET {
        return Err(StatusCode::METHOD_NOT_ALLOWED);
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    match url.path() {
        "/session" => Ok(Endpoint::Session),
        path => {
            let encoded = path.strip_prefix("/call/").ok_or(StatusCode::NOT_FOUND)?;
            // Base64 grows by 4/3; reject before decoding.
            if encoded.len() > max_message_bytes.div_ceil(3) * 4 {
                return Err(StatusCode::PAYLOAD_TOO_LARGE);
            }
            let bytes = URL_SAFE_NO_PAD
                .decode(encoded)
                .map_err(|_| StatusCode::BAD_REQUEST)?;
            Ok(Endpoint::Call(bytes))
        }
    }
}

fn response(
    url: servo::ServoUrl,
    timing: ResourceFetchTiming,
    status: StatusCode,
    body: Vec<u8>,
) -> Response {
    let mut response = Response::new(url, timing);
    response.headers.insert(
        http::header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    response.headers.insert(
        http::header::CACHE_CONTROL,
        HeaderValue::from_static("no-store"),
    );
    response.status = HttpStatus::new(status, status.canonical_reason().unwrap_or("").into());
    *response.body.lock() = ResponseBody::Done(body);
    response
}

fn status_body(status: StatusCode) -> Vec<u8> {
    format!(r#"{{"status":{}}}"#, status.as_u16()).into_bytes()
}

impl ProtocolHandler for Bridge {
    fn load<'a>(
        &'a self,
        request: &'a mut Request,
        _done_chan: &mut DoneChannel,
        _context: &FetchContext,
    ) -> Pin<Box<dyn Future<Output = Response> + Send + 'a>> {
        let url = request.current_url();
        let timing = ResourceFetchTiming::new(request.timing_type());
        let endpoint = match parse_endpoint(url.as_url(), &request.method, self.max_message_bytes) {
            Ok(endpoint) => endpoint,
            Err(status) => {
                return Box::pin(ready(response(url, timing, status, status_body(status))))
            }
        };
        // Attested by Servo: the origin of the document that issued the fetch.
        let origin = match &request.origin {
            RequestOrigin::Origin(origin) if origin.is_tuple() => {
                Some(origin.ascii_serialization().into_owned())
            }
            _ => None,
        };
        let (reply, receiver) = oneshot::channel();
        let delivered = (self.deliver)(BridgeCall {
            webview: request.target_webview_id,
            origin,
            endpoint,
            reply,
        });
        if !delivered {
            return Box::pin(ready(Response::network_error(
                NetworkError::ResourceLoadError("Velarium host is shutting down".into()),
            )));
        }
        Box::pin(async move {
            match receiver.await {
                Ok((status, body)) => response(url, timing, status, body),
                Err(_) => Response::network_error(NetworkError::ResourceLoadError(
                    "Velarium host did not answer".into(),
                )),
            }
        })
    }

    fn is_fetchable(&self) -> bool {
        true
    }

    /// Lets `https` app pages call the bridge without mixed-content blocking.
    fn is_secure(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(url: &str, method: Method) -> Result<Endpoint, StatusCode> {
        parse_endpoint(&Url::parse(url).unwrap(), &method, 64)
    }

    #[test]
    fn endpoints() {
        assert_eq!(
            parse("velarium://host/session", Method::GET),
            Ok(Endpoint::Session)
        );
        let encoded = URL_SAFE_NO_PAD.encode(br#"{"v":1}"#);
        assert_eq!(
            parse(&format!("velarium://host/call/{encoded}"), Method::GET),
            Ok(Endpoint::Call(br#"{"v":1}"#.to_vec()))
        );
    }

    #[test]
    fn rejects_everything_else() {
        use StatusCode as S;
        let cases = [
            ("velarium://evil/session", Method::GET, S::NOT_FOUND),
            ("velarium://host/", Method::GET, S::NOT_FOUND),
            ("velarium://host/shell", Method::GET, S::NOT_FOUND),
            (
                "velarium://host/session",
                Method::POST,
                S::METHOD_NOT_ALLOWED,
            ),
            ("velarium://host/session?x=1", Method::GET, S::BAD_REQUEST),
            ("velarium://host/session#x", Method::GET, S::BAD_REQUEST),
            (
                "velarium://host/call/not+base64!",
                Method::GET,
                S::BAD_REQUEST,
            ),
            ("velarium://host/call/e30=", Method::GET, S::BAD_REQUEST),
            ("https://host/session", Method::GET, S::NOT_FOUND),
        ];
        for (url, method, expected) in cases {
            assert_eq!(parse(url, method), Err(expected), "{url}");
        }
        let big = "A".repeat(100);
        assert_eq!(
            parse(&format!("velarium://host/call/{big}"), Method::GET),
            Err(StatusCode::PAYLOAD_TOO_LARGE)
        );
    }
}
