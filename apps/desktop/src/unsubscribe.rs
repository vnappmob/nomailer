//! The Unsubscribe helper in the desktop shell (card ux-59, D65).
//!
//! The target is read again from the stored message on every call, never
//! taken from the UI, and only for mail that is not junk. The one-click
//! POST of RFC 8058 goes through a client of its own: HTTPS only, no proxy,
//! no redirects, no cookies or credentials, a short timeout, and a resolver
//! that refuses any name with an address that is not public, so a message
//! cannot make the app reach the user's own network. See "Unsubscribe (card
//! ux-59, D65)" in the architecture document.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use nomailer_core::model::EmailId;
use nomailer_core::queue;
use nomailer_core::shell::Store as _;
use nomailer_core::shell::http::{HttpError, HttpRequest, HttpResponse};
use nomailer_core::unsubscribe::{self, UnsubscribeAction, is_public_host_name};
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use serde::Serialize;

use crate::mail::{App, store_error};
use crate::platform::{OsRandom, SystemClock};

/// How long the one-click request may take in all.
const TIMEOUT: Duration = Duration::from_secs(15);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// The reading pane's view of the action offered for a message.
#[derive(Debug, Serialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UnsubscribeDto {
    /// `oneClick`, `mail` or `page`.
    pub kind: &'static str,
    /// Where the action goes: a host name or a mail domain.
    pub domain: String,
    /// For `mail`: the recipient, subject and body of the message to be
    /// sent, all shown in the confirmation.
    pub to: Option<String>,
    pub subject: Option<String>,
    pub body: Option<String>,
}

impl UnsubscribeDto {
    pub fn of(action: &UnsubscribeAction) -> Self {
        let (to, subject, body) = match action {
            UnsubscribeAction::Mail(m) => (
                Some(m.to.clone()),
                Some(m.subject.clone()),
                Some(m.body.clone()),
            ),
            _ => (None, None, None),
        };
        Self {
            kind: action.kind(),
            domain: action.domain(),
            to,
            subject,
            body,
        }
    }
}

/// The action offered for a stored message, or `None` when there is none
/// or the message is junk.
pub fn offered(app: &App, email: EmailId) -> Result<Option<UnsubscribeAction>, String> {
    if !crate::mail::may_unsubscribe(&app.store, email)? {
        return Ok(None);
    }
    let Some(raw) = app.store.raw_body(email).map_err(|e| store_error(&e))? else {
        return Ok(None);
    };
    Ok(unsubscribe::of(&raw).and_then(|u| u.action(true)))
}

/// Carries out the action the reader confirmed. `kind` and `domain` are
/// what the confirmation named; if the message now offers anything else,
/// nothing is done.
pub async fn run(app: &App, email: EmailId, kind: &str, domain: &str) -> Result<(), String> {
    let action =
        offered(app, email)?.ok_or("This message no longer offers a way to unsubscribe.")?;
    if action.kind() != kind || action.domain() != domain {
        return Err("The way to unsubscribe changed; open the message again.".into());
    }
    match action {
        UnsubscribeAction::OneClick { url } => {
            let result = one_click(&url).await;
            crate::logging::info(
                "app",
                &format!(
                    "one-click unsubscribe: {}",
                    if result.is_ok() { "done" } else { "failed" }
                ),
            );
            result
        }
        UnsubscribeAction::Mail(_) => {
            queue::unsubscribe_by_mail(&app.store, &OsRandom, &SystemClock, email)
                .map_err(|e| crate::mail::queue_error(&e))?;
            app.wake_queue();
            Ok(())
        }
        UnsubscribeAction::Page { url } => {
            let url = checked_url(&url)?;
            // The address is not logged: it identifies the reader.
            crate::native::open_outside(&url)
                .map_err(|_| "The browser could not be opened.".to_owned())
        }
    }
}

/// Parses a kept address again and checks it as the core did: `https:`, a
/// public host name (never an address), no user part, the default port.
fn checked_url(url: &str) -> Result<tauri::Url, String> {
    let refused = || "This unsubscribe address is not allowed.".to_owned();
    let parsed = tauri::Url::parse(url).map_err(|_| refused())?;
    let host_ok = parsed.domain().is_some_and(is_public_host_name);
    if parsed.scheme() != "https"
        || !host_ok
        || parsed.port().is_some()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return Err(refused());
    }
    Ok(parsed)
}

/// Sends the RFC 8058 POST for `url` and reads its outcome.
async fn one_click(url: &str) -> Result<(), String> {
    checked_url(url)?;
    let client = one_click_client()?;
    let request = unsubscribe::one_click_request(url);
    unsubscribe::one_click_outcome(send(&client, request).await)
}

/// The client for one-click requests.
fn one_click_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .https_only(true)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .referer(false)
        .dns_resolver(PublicOnly)
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(TIMEOUT)
        .user_agent("nomailer")
        .build()
        .map_err(|e| e.without_url().to_string())
}

async fn send(client: &reqwest::Client, request: HttpRequest) -> Result<HttpResponse, HttpError> {
    let fail = |e: reqwest::Error| {
        if e.is_timeout() {
            HttpError::Timeout
        } else {
            // The detail is not shown: it may hold the address.
            HttpError::Network(String::new())
        }
    };
    let mut builder = client.post(&request.url).body(request.body);
    for (name, value) in &request.headers {
        builder = builder.header(name, value);
    }
    let mut response = builder.send().await.map_err(fail)?;
    let status = response.status().as_u16();
    // Read a little of the answer so the connection ends cleanly; its
    // content is not used.
    let limit = request.max_body.unwrap_or(0);
    let mut read = 0;
    while read < limit {
        match response.chunk().await {
            Ok(Some(chunk)) => read += chunk.len(),
            _ => break,
        }
    }
    Ok(HttpResponse {
        status,
        headers: Vec::new(),
        body: Vec::new(),
    })
}

/// Resolves with the system's resolver and refuses a name when any of its
/// addresses is not public. The connection is made to the addresses checked
/// here, so a second lookup cannot point it elsewhere.
struct PublicOnly;

impl Resolve for PublicOnly {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            if !is_public_host_name(&host) {
                return Err(refused());
            }
            let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 443))
                .await?
                .collect();
            public_only(addrs).map(|a| Box::new(a.into_iter()) as Addrs)
        })
    }
}

fn refused() -> Box<dyn std::error::Error + Send + Sync> {
    "the address is not public".into()
}

/// The addresses when there is at least one and every one is public.
fn public_only(
    addrs: Vec<SocketAddr>,
) -> Result<Vec<SocketAddr>, Box<dyn std::error::Error + Send + Sync>> {
    if addrs.is_empty() || !addrs.iter().all(|a| is_public_ip(a.ip())) {
        return Err(refused());
    }
    Ok(addrs)
}

/// Whether an address is a public unicast address: not loopback, private,
/// link-local, shared, reserved, documentation, multicast or unspecified,
/// and for IPv6 inside global unicast `2000::/3`, with the IPv4 address an
/// IPv6 address carries (mapped, NAT64, 6to4) checked as IPv4.
pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => is_public_v6(v6),
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(a == 0
        || a == 10
        || a == 127
        || a >= 224
        || (a == 100 && (64..128).contains(&b))
        || (a == 169 && b == 254)
        || (a == 172 && (16..32).contains(&b))
        || (a == 192 && b == 168)
        || (a == 192 && b == 0 && (c == 0 || c == 2))
        || (a == 192 && b == 88 && c == 99)
        || (a == 198 && (18..20).contains(&b))
        || (a == 198 && b == 51 && c == 100)
        || (a == 203 && b == 0 && c == 113))
}

fn is_public_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_public_v4(v4);
    }
    let s = ip.segments();
    let embedded = |hi: u16, lo: u16| Ipv4Addr::from((u32::from(hi) << 16) | u32::from(lo));
    // NAT64 (64:ff9b::/96) carries an IPv4 address in its last 32 bits.
    if s[0] == 0x0064 && s[1] == 0xff9b && s[2..6] == [0, 0, 0, 0] {
        return is_public_v4(embedded(s[6], s[7]));
    }
    // 6to4 (2002::/16) carries one in bits 16 to 48.
    if s[0] == 0x2002 {
        return is_public_v4(embedded(s[1], s[2]));
    }
    let global_unicast = (s[0] & 0xe000) == 0x2000;
    let teredo = s[0] == 0x2001 && s[1] == 0;
    let documentation = s[0] == 0x2001 && s[1] == 0x0db8;
    let benchmarking = s[0] == 0x2001 && s[1] == 0x0002 && s[2] == 0;
    // ORCHID and other IETF protocol assignments below 2001:200::/23.
    let ietf = s[0] == 0x2001 && s[1] < 0x0200;
    global_unicast && !teredo && !documentation && !benchmarking && !ietf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_addresses_pass() {
        for good in [
            "93.184.215.14",
            "8.8.8.8",
            "2606:4700::6810:84e5",
            "::ffff:8.8.8.8",
            "64:ff9b::808:808",
            "2002:808:808::1",
        ] {
            assert!(is_public_ip(good.parse().unwrap()), "{good}");
        }
        for bad in [
            "0.0.0.0",
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "192.0.2.1",
            "198.18.0.1",
            "198.51.100.1",
            "203.0.113.1",
            "224.0.0.1",
            "255.255.255.255",
            "240.0.0.1",
            "::",
            "::1",
            "fe80::1",
            "fc00::1",
            "fd12:3456::1",
            "fec0::1",
            "ff02::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "64:ff9b::7f00:1",
            "2002:7f00:1::1",
            "2001:db8::1",
            "2001::1",
            "100::1",
            "::127.0.0.1",
        ] {
            assert!(!is_public_ip(bad.parse().unwrap()), "{bad}");
        }
    }

    #[test]
    fn a_name_with_any_private_address_is_refused() {
        let public: SocketAddr = "93.184.215.14:443".parse().unwrap();
        let private: SocketAddr = "10.0.0.1:443".parse().unwrap();
        assert!(public_only(vec![public]).is_ok());
        assert!(public_only(vec![public, private]).is_err());
        assert!(public_only(Vec::new()).is_err());
    }

    #[test]
    fn urls_are_checked_again() {
        assert!(checked_url("https://list.example.test/u?id=1").is_ok());
        for bad in [
            "http://list.example.test/u",
            "https://127.0.0.1/u",
            "https://[::1]/u",
            "https://localhost/u",
            "https://user@list.example.test/u",
            "https://list.example.test:8443/u",
            "file:///etc/hosts",
            "https://0x7f000001/u",
            "https://2130706433/u",
        ] {
            assert!(checked_url(bad).is_err(), "{bad}");
        }
    }

    /// Serves one HTTP answer on a local port and hands back the request.
    fn serve_once(answer: &'static str) -> (u16, std::sync::mpsc::Receiver<Vec<u8>>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut request = Vec::new();
            let mut buf = [0u8; 4096];
            while let Ok(n) = stream.read(&mut buf) {
                if n == 0 {
                    break;
                }
                request.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&request);
                if text.contains("\r\n\r\n") && text.ends_with("One-Click") {
                    break;
                }
            }
            let _ = tx.send(request);
            let _ = stream.write_all(answer.as_bytes());
        });
        (port, rx)
    }

    /// The request as it goes on the wire, through a client with the same
    /// settings but plain HTTP to a local test port (the real client
    /// refuses both).
    #[test]
    fn the_post_on_the_wire_has_the_rfc_8058_shape_and_no_redirect_is_followed() {
        let (port, rx) = serve_once(
            "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/next\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .referer(false)
            .timeout(TIMEOUT)
            .user_agent("nomailer")
            .build()
            .unwrap();
        let request = unsubscribe::one_click_request(&format!("http://127.0.0.1:{port}/u/opaque"));
        let answer = crate::commands::block_on(send(&client, request));
        assert_eq!(answer.as_ref().map(|a| a.status), Ok(302));
        assert!(
            unsubscribe::one_click_outcome(answer)
                .unwrap_err()
                .contains("redirect")
        );
        let wire = String::from_utf8(rx.recv().unwrap()).unwrap();
        let lower = wire.to_ascii_lowercase();
        assert!(wire.starts_with("POST /u/opaque HTTP/1.1\r\n"), "{wire}");
        assert!(lower.contains("content-type: application/x-www-form-urlencoded\r\n"));
        assert!(lower.contains("content-length: 26\r\n"));
        assert!(wire.ends_with("\r\n\r\nList-Unsubscribe=One-Click"));
        for header in ["cookie:", "authorization:", "referer:"] {
            assert!(!lower.contains(header), "{header}");
        }
    }

    #[test]
    fn the_real_client_refuses_local_targets_before_connecting() {
        for url in [
            "https://127.0.0.1/u",
            "https://localhost/u",
            "http://list.example.test/u",
        ] {
            assert!(crate::commands::block_on(one_click(url)).is_err(), "{url}");
        }
        // A name the resolver refuses is never connected to.
        let client = one_click_client().unwrap();
        let request = unsubscribe::one_click_request("https://localhost/u");
        assert!(crate::commands::block_on(send(&client, request)).is_err());
    }
}
