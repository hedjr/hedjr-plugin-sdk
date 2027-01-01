//! Makes the web requests of notification and price plugins, and decides which
//! ones.
//!
//! This is the only way a plugin reaches the network. A request has to pass,
//! in this order:
//!
//! 1. Its URL is parsed once, and only the parsed form is used from then on.
//! 2. Its scheme, host and port are exactly those of one of the plugin's
//!    servers: the ones in its manifest, or the one the user entered.
//! 3. It has no header that hedjr or the connection decides about.
//! 4. The host's addresses are looked up and checked, and the connection is
//!    made to one of those, so a second lookup can't change it.
//!
//! Redirects aren't followed, and proxies aren't used, because a proxy would
//! do the lookup itself.

use {
    reqwest::{
        dns::{Addrs, Name, Resolve, Resolving},
        header::{HeaderMap, HeaderName, HeaderValue},
        redirect, Method, Url,
    },
    std::{
        error::Error,
        io,
        net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs},
        sync::{mpsc, Arc},
        time::{Duration, Instant},
    },
    url::Host,
};

/// For everything a plugin does in one call: for one message, one search, or the
/// prices of one security.
pub(crate) const TOTAL_TIME: Duration = Duration::from_secs(30);
const REQUEST_TIME: Duration = Duration::from_secs(10);
const MAX_REQUESTS: usize = 10;
/// Of a request, and of an answer.
const MAX_BYTES: usize = 1024 * 1024;

/// Names hedjr, and nothing about its version, server or user.
const USER_AGENT: &str = "hedjr";

/// Decided by hedjr or the connection. Those for proxies are in here because
/// some servers let them change which host a request is for.
const REFUSED_HEADERS: [&str; 11] = [
    "host",
    "content-length",
    "transfer-encoding",
    "connection",
    "keep-alive",
    "te",
    "trailer",
    "upgrade",
    "user-agent",
    "forwarded",
    "via",
];
const REFUSED_HEADER_PREFIXES: [&str; 2] = ["proxy-", "x-forwarded-"];

/// A server the plugin may connect to.
#[derive(Debug, Clone)]
pub(crate) struct AllowedServer {
    pub url: Url,
    /// Those have to be public. A user can enter one on their own network.
    pub from_manifest: bool,
}

pub(crate) struct Request {
    pub method: Method,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

#[derive(Debug)]
pub(crate) struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

#[derive(Debug, PartialEq)]
pub(crate) enum RequestError {
    Refused(String),
    Failed(String),
    TimedOut,
}

type Lookup = Arc<dyn Fn(&str) -> io::Result<Vec<IpAddr>> + Send + Sync>;

/// What a plugin may do in one call, and what it did so far.
pub(crate) struct Access {
    servers: Vec<AllowedServer>,
    deadline: Instant,
    request_time: Duration,
    requests: usize,
    timed_out: bool,
    lookup: Lookup,
}

impl Access {
    pub fn new(servers: Vec<AllowedServer>, time: Duration) -> Self {
        Access {
            servers,
            deadline: Instant::now() + time,
            request_time: REQUEST_TIME,
            requests: 0,
            timed_out: false,
            lookup: Arc::new(|host| {
                Ok((host, 0)
                    .to_socket_addrs()?
                    .map(|address| address.ip())
                    .collect())
            }),
        }
    }

    pub fn remaining(&self) -> Duration {
        self.deadline.saturating_duration_since(Instant::now())
    }

    /// Whether a request or the whole call took too long.
    pub fn timed_out(&self) -> bool {
        self.timed_out || self.remaining().is_zero()
    }

    pub fn send(&mut self, request: Request) -> Result<Response, RequestError> {
        self.requests += 1;
        if self.requests > MAX_REQUESTS {
            return refuse(format!(
                "a plugin can make at most {MAX_REQUESTS} requests each time hedjr uses it"
            ));
        }
        let deadline = self.deadline.min(Instant::now() + self.request_time);
        let result = self.send_before(request, deadline);
        self.timed_out |= matches!(result, Err(RequestError::TimedOut));
        result
    }

    fn send_before(&self, request: Request, deadline: Instant) -> Result<Response, RequestError> {
        let (url, server) = self.check_url(&request.url)?;
        let headers = check_headers(&request.headers)?;
        let size = url.as_str().len()
            + request
                .headers
                .iter()
                .map(|(name, value)| name.len() + value.len())
                .sum::<usize>()
            + request.body.len();
        if size > MAX_BYTES {
            return refuse("the request is larger than 1 MB".to_string());
        }
        let addresses = self.check_addresses(&url, server.from_manifest, deadline)?;
        perform(
            request.method,
            url,
            headers,
            request.body,
            addresses,
            deadline,
        )
    }

    /// The parsed URL, and the server it belongs to.
    fn check_url(&self, text: &str) -> Result<(Url, &AllowedServer), RequestError> {
        let Ok(url) = Url::parse(text) else {
            return refuse("the request's URL isn't valid".to_string());
        };
        if !url.username().is_empty() || url.password().is_some() {
            return refuse("a URL can't contain a user name or password".to_string());
        }
        let same = |server: &&AllowedServer| {
            server.url.scheme() == url.scheme()
                && server.url.host() == url.host()
                && server.url.port_or_known_default() == url.port_or_known_default()
        };
        // When the user entered a server that is also in the manifest, they
        // chose it themselves.
        let matching = || self.servers.iter().filter(same);
        let found = matching()
            .find(|server| !server.from_manifest)
            .or_else(|| matching().next());
        match found {
            Some(server) if url.host().is_some() => Ok((url, server)),
            _ => refuse(format!(
                "{} isn't one of the plugin's servers",
                url.origin().ascii_serialization()
            )),
        }
    }

    /// The addresses of the URL's host that may be connected to; never none.
    fn check_addresses(
        &self,
        url: &Url,
        from_manifest: bool,
        deadline: Instant,
    ) -> Result<Vec<IpAddr>, RequestError> {
        let (host, found) = match url.host() {
            Some(Host::Ipv4(ip)) => (ip.to_string(), vec![IpAddr::V4(ip)]),
            Some(Host::Ipv6(ip)) => (ip.to_string(), vec![IpAddr::V6(ip)]),
            Some(Host::Domain(name)) => (name.to_string(), self.look_up(name, deadline)?),
            None => return refuse("the request's URL has no host".to_string()),
        };
        let allowed: Vec<IpAddr> = found
            .iter()
            .copied()
            .filter(|ip| is_allowed(AddressKind::of(*ip), from_manifest))
            .collect();
        // A name in a manifest never has a reason to lead elsewhere too. At
        // home, a computer can have a link-local address beside its usual one.
        if allowed.is_empty() || (from_manifest && allowed.len() < found.len()) {
            return refuse(if from_manifest {
                format!("{host} doesn't lead to a public address")
            } else {
                format!("{host} leads to an address that plugins can't connect to")
            });
        }
        Ok(allowed)
    }

    /// The system's lookup has no time limit, so it runs on its own thread.
    fn look_up(&self, host: &str, deadline: Instant) -> Result<Vec<IpAddr>, RequestError> {
        let (sender, receiver) = mpsc::channel();
        let (lookup, name) = (Arc::clone(&self.lookup), host.to_string());
        std::thread::spawn(move || {
            let _ = sender.send(lookup(&name));
        });
        match receiver.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(Ok(addresses)) if !addresses.is_empty() => Ok(addresses),
            Ok(_) => Err(RequestError::Failed(format!(
                "there is no server called {host}"
            ))),
            Err(_) => Err(RequestError::TimedOut),
        }
    }
}

fn refuse<T>(reason: String) -> Result<T, RequestError> {
    Err(RequestError::Refused(reason))
}

fn check_headers(headers: &[(String, String)]) -> Result<HeaderMap, RequestError> {
    let mut checked = HeaderMap::new();
    for (name, value) in headers {
        let (Ok(parsed), Ok(value)) = (
            HeaderName::from_bytes(name.as_bytes()),
            HeaderValue::from_bytes(value.as_bytes()),
        ) else {
            return refuse(format!("the header {name:?} isn't valid"));
        };
        let is_refused = REFUSED_HEADERS.contains(&parsed.as_str())
            || REFUSED_HEADER_PREFIXES
                .iter()
                .any(|prefix| parsed.as_str().starts_with(prefix));
        if is_refused {
            return refuse(format!("a plugin can't set the header '{parsed}'"));
        }
        checked.append(parsed, value);
    }
    Ok(checked)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AddressKind {
    Public,
    /// On the user's own computer or network.
    Private,
    /// Where cloud providers offer credentials to the machine.
    LinkLocal,
    /// Unspecified, multicast, or not in normal use.
    Reserved,
}

fn is_allowed(kind: AddressKind, from_manifest: bool) -> bool {
    match kind {
        AddressKind::Public => true,
        AddressKind::Private => !from_manifest,
        AddressKind::LinkLocal | AddressKind::Reserved => false,
    }
}

impl AddressKind {
    fn of(ip: IpAddr) -> Self {
        match ip {
            IpAddr::V4(ip) => Self::of_v4(ip),
            IpAddr::V6(ip) => match embedded_v4(ip) {
                Some(ip) => Self::of_v4(ip),
                None => Self::of_v6(ip),
            },
        }
    }

    fn of_v4(ip: Ipv4Addr) -> Self {
        match ip.octets() {
            [10, ..] | [127, ..] | [192, 168, ..] => AddressKind::Private,
            [172, b, ..] if (16..32).contains(&b) => AddressKind::Private,
            // Shared by the customers of a provider, and used by some VPNs.
            [100, b, ..] if (64..128).contains(&b) => AddressKind::Private,
            [169, 254, ..] => AddressKind::LinkLocal,
            // "This network", protocol assignments, documentation, the old
            // 6to4 relays and benchmarks.
            [0, ..]
            | [192, 0, 0, _]
            | [192, 0, 2, _]
            | [198, 51, 100, _]
            | [203, 0, 113, _]
            | [192, 88, 99, _]
            | [198, 18 | 19, ..] => AddressKind::Reserved,
            // Multicast, reserved and broadcast.
            [224..=255, ..] => AddressKind::Reserved,
            _ => AddressKind::Public,
        }
    }

    /// Public is what is known to be, so anything new is refused.
    fn of_v6(ip: Ipv6Addr) -> Self {
        let segments = ip.segments();
        match segments {
            _ if ip == Ipv6Addr::LOCALHOST => AddressKind::Private,
            [a, ..] if a & 0xfe00 == 0xfc00 => AddressKind::Private,
            [a, ..] if a & 0xffc0 == 0xfe80 => AddressKind::LinkLocal,
            // Protocol assignments and documentation.
            [0x2001, b, ..] if b < 0x0200 || b == 0x0db8 => AddressKind::Reserved,
            [0x3fff, b, ..] if b < 0x1000 => AddressKind::Reserved,
            [a, ..] if a & 0xe000 == 0x2000 => AddressKind::Public,
            _ => AddressKind::Reserved,
        }
    }
}

/// The IPv4 address that an IPv6 address stands for: mapped, compatible,
/// NAT64 or 6to4.
fn embedded_v4(ip: Ipv6Addr) -> Option<Ipv4Addr> {
    let from = |high: u16, low: u16| {
        let ([a, b], [c, d]) = (high.to_be_bytes(), low.to_be_bytes());
        Some(Ipv4Addr::new(a, b, c, d))
    };
    match ip.segments() {
        // `::` and `::1` are addresses of their own.
        [0, 0, 0, 0, 0, 0, 0, 0 | 1] => None,
        [0, 0, 0, 0, 0, 0 | 0xffff, high, low] => from(high, low),
        [0x64, 0xff9b, 0, 0, 0, 0, high, low] => from(high, low),
        [0x2002, high, low, ..] => from(high, low),
        _ => None,
    }
}

/// Gives the checked addresses for whatever name is asked for, so nothing is
/// ever looked up again.
struct Checked(Vec<IpAddr>);

impl Resolve for Checked {
    fn resolve(&self, _: Name) -> Resolving {
        // The port of the URL replaces the zero.
        let addresses: Vec<SocketAddr> = self.0.iter().map(|ip| (*ip, 0).into()).collect();
        Box::pin(async move { Ok(Box::new(addresses.into_iter()) as Addrs) })
    }
}

/// Plugins run on threads for blocking work, so this can wait.
fn perform(
    method: Method,
    url: Url,
    headers: HeaderMap,
    body: Vec<u8>,
    addresses: Vec<IpAddr>,
    deadline: Instant,
) -> Result<Response, RequestError> {
    // The limit is on everything together, including reading the answer.
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(RequestError::TimedOut);
    }
    let failed = |e: &dyn Error| RequestError::Failed(root_cause(e));
    let client = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .redirect(redirect::Policy::none())
        .no_proxy()
        .dns_resolver(Arc::new(Checked(addresses)))
        .build()
        .map_err(|e| failed(&e))?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| failed(&e))?;
    let answer = async {
        let mut response = client
            .request(method, url)
            .headers(headers)
            .body(body)
            .send()
            .await
            .map_err(|e| failed(&e))?;
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|e| failed(&e))? {
            if body.len() + chunk.len() > MAX_BYTES {
                return Err(RequestError::Failed(
                    "the answer is larger than 1 MB".to_string(),
                ));
            }
            body.extend_from_slice(&chunk);
        }
        Ok(Response {
            status: response.status().as_u16(),
            headers: response
                .headers()
                .iter()
                .map(|(name, value)| {
                    let value = String::from_utf8_lossy(value.as_bytes()).into_owned();
                    (name.to_string(), value)
                })
                .collect(),
            body,
        })
    };
    runtime
        .block_on(async { tokio::time::timeout(remaining, answer).await })
        .unwrap_or(Err(RequestError::TimedOut))
}

/// reqwest's own message has the whole URL, which can contain a secret.
fn root_cause(error: &dyn Error) -> String {
    let mut cause = error;
    while let Some(source) = cause.source() {
        cause = source;
    }
    cause.to_string()
}

#[cfg(test)]
#[path = "network_tests.rs"]
mod tests;
