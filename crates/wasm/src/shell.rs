//! The core's shell traits on browser APIs. See the architecture document,
//! "P4: web shell foundation", "Shell traits in the browser".

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Duration;

use js_sys::{Promise, Uint8Array};
use nomailer_core::shell::http::{HttpError, HttpRequest, HttpResponse};
use nomailer_core::shell::secrets::SecretError;
use nomailer_core::shell::{Clock, HttpClient, Random, SecretStore};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    AbortController, AbortSignal, Headers, ReadableStreamDefaultReader, Request, RequestCache,
    RequestCredentials, RequestInit, RequestRedirect, Response, Window,
};

/// Longest wait for one response.
const TIMEOUT_MILLIS: u32 = 60_000;

pub fn window() -> Option<Window> {
    web_sys::window()
}

/// A short description of a JavaScript error, without server data.
fn js_error(e: &JsValue) -> String {
    if let Some(ex) = e.dyn_ref::<web_sys::DomException>() {
        return ex.name();
    }
    if let Some(err) = e.dyn_ref::<js_sys::Error>() {
        return String::from(err.message());
    }
    e.as_string().unwrap_or_else(|| "unknown error".into())
}

fn is_timeout(e: &JsValue) -> bool {
    e.dyn_ref::<web_sys::DomException>()
        .is_some_and(|ex| ex.name() == "TimeoutError")
}

/// HTTP over `fetch`. The browser handles TLS, cookies (none are used) and
/// redirects; a request blocked by CORS fails like a network error.
#[derive(Debug, Clone, Copy, Default)]
pub struct FetchHttp;

async fn fetch(request: HttpRequest) -> Result<HttpResponse, JsValue> {
    let init = RequestInit::new();
    init.set_method(&request.method);
    let headers = Headers::new()?;
    for (name, value) in &request.headers {
        headers.set(name, value)?;
    }
    init.set_headers(&headers);
    if !request.body.is_empty() {
        init.set_body(&Uint8Array::from(request.body.as_slice()));
    }
    init.set_redirect(RequestRedirect::Follow);
    // No cookies, and no browser sign-in prompt on a 401: credentials are
    // only ever the Authorization header the core sets.
    init.set_credentials(RequestCredentials::Omit);
    init.set_signal(Some(&AbortSignal::timeout_with_u32(TIMEOUT_MILLIS)));
    let req = Request::new_with_str_and_init(&request.url, &init)?;
    let win = window().ok_or_else(|| JsValue::from_str("no window"))?;
    let response: Response = JsFuture::from(win.fetch_with_request(&req))
        .await?
        .dyn_into()?;
    let mut list = Vec::new();
    if let Some(entries) = js_sys::try_iter(&response.headers())? {
        for entry in entries {
            let pair: js_sys::Array = entry?.dyn_into()?;
            if let (Some(name), Some(value)) = (pair.get(0).as_string(), pair.get(1).as_string()) {
                list.push((name, value));
            }
        }
    }
    let buffer = JsFuture::from(response.array_buffer()?).await?;
    let array = Uint8Array::new(&buffer);
    // The browser has read the whole answer by now; the cut only spares the
    // copy into the module's memory.
    let body = match request.max_body {
        Some(max) if (array.length() as usize) > max.saturating_add(1) => {
            let end = u32::try_from(max.saturating_add(1)).unwrap_or(u32::MAX);
            array.subarray(0, end).to_vec()
        }
        _ => array.to_vec(),
    };
    Ok(HttpResponse {
        status: response.status(),
        headers: list,
        body,
    })
}

impl HttpClient for FetchHttp {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        fetch(request).await.map_err(|e| {
            if is_timeout(&e) {
                HttpError::Timeout
            } else {
                HttpError::Network(format!(
                    "the browser could not complete the request: {}",
                    js_error(&e)
                ))
            }
        })
    }
}

/// What opening a push stream gave.
#[cfg_attr(test, allow(dead_code))]
pub enum Opened {
    /// A `text/event-stream` body, read as it arrives.
    Stream(ReadableStreamDefaultReader),
    /// An answer that is not a success.
    Status(u16),
    /// A success the page cannot read as a stream: no readable body.
    NoBody,
    /// A success that is not an event stream (a proxy's page, say).
    NotEvents,
}

/// Opens a long-lived response (the push stream, card p4-11). Unlike
/// [`FetchHttp`], the body has no overall timeout: only the answer's headers
/// must arrive within the usual limit. The browser's cache is bypassed with
/// the request's cache mode rather than a `Cache-Control` header, which the
/// reference server's CORS answer does not allow.
///
/// # Errors
///
/// A JavaScript error when the request cannot be made or fails.
#[cfg_attr(test, allow(dead_code))]
pub async fn open_stream(request: &HttpRequest) -> Result<Opened, JsValue> {
    let init = RequestInit::new();
    init.set_method(&request.method);
    let headers = Headers::new()?;
    for (name, value) in &request.headers {
        if !name.eq_ignore_ascii_case("cache-control") {
            headers.set(name, value)?;
        }
    }
    init.set_headers(&headers);
    init.set_redirect(RequestRedirect::Follow);
    init.set_credentials(RequestCredentials::Omit);
    init.set_cache(RequestCache::NoStore);
    let controller = AbortController::new()?;
    init.set_signal(Some(&controller.signal()));
    let req = Request::new_with_str_and_init(&request.url, &init)?;
    let win = window().ok_or_else(|| JsValue::from_str("no window"))?;
    // Abort if the headers do not arrive in time; the body may then take
    // as long as the server keeps it open.
    let abort: js_sys::Function = js_sys::Reflect::get(&controller, &"abort".into())?.dyn_into()?;
    let timer = win.set_timeout_with_callback_and_timeout_and_arguments_0(
        &abort.bind0(&controller),
        i32::try_from(TIMEOUT_MILLIS).unwrap_or(i32::MAX),
    )?;
    let fetched = JsFuture::from(win.fetch_with_request(&req)).await;
    win.clear_timeout_with_handle(timer);
    let response: Response = fetched?.dyn_into()?;
    let status = response.status();
    let body = response.body();
    if !(200..300).contains(&status) {
        if let Some(body) = body {
            let _ = body.cancel();
        }
        return Ok(Opened::Status(status));
    }
    let events = response
        .headers()
        .get("content-type")?
        .is_some_and(|t| t.to_ascii_lowercase().starts_with("text/event-stream"));
    match body {
        None => Ok(Opened::NoBody),
        Some(body) if !events => {
            let _ = body.cancel();
            Ok(Opened::NotEvents)
        }
        Some(body) => Ok(Opened::Stream(ReadableStreamDefaultReader::new(&body)?)),
    }
}

/// Waits up to `millis` on a promise that `wake` may resolve early; the
/// timer and the wake share one promise.
#[cfg_attr(test, allow(dead_code))]
pub fn timer(millis: i32, wake: impl FnOnce(js_sys::Function)) -> Promise {
    let mut wake = Some(wake);
    Promise::new(&mut |resolve, _reject| {
        if let Some(win) = window() {
            let _ = win.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, millis);
        } else {
            let _ = resolve.call0(&JsValue::NULL);
        }
        if let Some(wake) = wake.take() {
            wake(resolve);
        }
    })
}

/// `Date.now()` and `setTimeout`.
#[derive(Debug, Clone, Copy, Default)]
pub struct BrowserClock;

impl Clock for BrowserClock {
    #[allow(clippy::cast_possible_truncation)]
    fn now_unix_millis(&self) -> i64 {
        // Unit tests run natively, where there is no `Date`.
        #[cfg(test)]
        return tests::NOW.with(std::cell::Cell::get);
        // Whole milliseconds well inside the range of i64.
        #[cfg(not(test))]
        return js_sys::Date::now() as i64;
    }

    async fn sleep(&self, duration: Duration) {
        let millis = i32::try_from(duration.as_millis()).unwrap_or(i32::MAX);
        let promise = Promise::new(&mut |resolve, _reject| {
            if let Some(win) = window() {
                let _ = win.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, millis);
            } else {
                let _ = resolve.call0(&JsValue::NULL);
            }
        });
        let _ = JsFuture::from(promise).await;
    }
}

/// `crypto.getRandomValues`, the browser's cryptographically secure source.
#[derive(Debug, Clone, Copy, Default)]
pub struct BrowserRandom;

impl Random for BrowserRandom {
    fn fill_bytes(&self, buf: &mut [u8]) {
        // Unit tests run natively: predictable bytes, never used outside them.
        #[cfg(test)]
        for byte in buf.iter_mut() {
            *byte = tests::next_byte();
        }
        #[cfg(not(test))]
        Self::fill_secure(buf);
    }
}

impl BrowserRandom {
    #[cfg(not(test))]
    fn fill_secure(buf: &mut [u8]) {
        // The call takes at most 65,536 bytes at a time. Without a crypto
        // object nothing secure can be offered, so stop rather than fill
        // with predictable bytes.
        let crypto = window()
            .and_then(|w| w.crypto().ok())
            .unwrap_or_else(|| wasm_bindgen::throw_str("the browser has no crypto object"));
        for chunk in buf.chunks_mut(65_536) {
            if crypto.get_random_values_with_u8_array(chunk).is_err() {
                wasm_bindgen::throw_str("the browser could not provide random bytes");
            }
        }
    }
}

/// Secrets in the module's memory only: never in browser storage, gone when
/// the tab closes (invariant 8).
#[derive(Debug, Default)]
pub struct MemorySecrets {
    secrets: RefCell<HashMap<String, String>>,
}

impl MemorySecrets {
    /// Whether `key` holds exactly `value`; for markers that are not
    /// secrets, read without waiting.
    pub fn holds(&self, key: &str, value: &str) -> bool {
        self.secrets.borrow().get(key).is_some_and(|v| v == value)
    }
}

impl SecretStore for MemorySecrets {
    async fn get(&self, key: &str) -> Result<Option<String>, SecretError> {
        Ok(self.secrets.borrow().get(key).cloned())
    }

    async fn set(&self, key: &str, secret: &str) -> Result<(), SecretError> {
        self.secrets
            .borrow_mut()
            .insert(key.to_owned(), secret.to_owned());
        Ok(())
    }

    async fn delete(&self, key: &str) -> Result<(), SecretError> {
        self.secrets.borrow_mut().remove(key);
        Ok(())
    }
}

/// Test doubles for the browser's clock and random source.
#[cfg(test)]
pub mod tests {
    use std::cell::Cell;

    thread_local! {
        /// What `BrowserClock` reports, in milliseconds.
        pub static NOW: Cell<i64> = const { Cell::new(1_800_000_000_000) };
        static COUNTER: Cell<u8> = const { Cell::new(0) };
    }

    pub fn set_now(millis: i64) {
        NOW.with(|n| n.set(millis));
    }

    pub fn next_byte() -> u8 {
        COUNTER.with(|c| {
            let v = c.get().wrapping_add(7);
            c.set(v);
            v
        })
    }
}
