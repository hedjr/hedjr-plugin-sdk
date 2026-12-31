//! Notification plugins: sending hedjr's messages to a service.

use {
    crate::Options,
    std::{cell::RefCell, collections::VecDeque, fmt},
};

/// A notification plugin. hedjr calls it once for each message.
pub trait Notifier {
    /// Sends one message. `http` is the only way to reach the network, and only
    /// reaches the plugin's settings of the type `server`.
    ///
    /// The error is shown to the user under Settings → Notifications, so say
    /// what they can do about it. hedjr doesn't try a message again.
    fn send(message: &Message, settings: &Settings, http: &dyn HttpClient) -> Result<(), String>;
}

/// The values of the settings in `hedjr-plugin.json`, by their key. One that
/// the user left empty has its default, and is missing if it has none.
pub type Settings = Options;

/// A finished message. hedjr decides what it says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// Starts with the name of the space in brackets, such as
    /// "[Household] Food:Groceries is over budget".
    pub title: String,
    /// One or more sentences.
    pub text: String,
    /// The type, such as "Budget".
    pub label: String,
    /// One emoji, as a character.
    pub emoji: String,
    pub priority: Priority,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Priority {
    Low,
    Normal,
    High,
}

/// Makes web requests. In hedjr that's hedjr itself, and in a test it's
/// [`TestClient`].
pub trait HttpClient {
    /// An answer with an error status, or a redirect, is an answer too: it's
    /// `Ok`, so check [`Response::is_success`].
    fn send(&self, request: Request) -> Result<Response, HttpError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Put,
    Patch,
    Delete,
}

/// A web request, at most 1 MB.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub method: Method,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn new(method: Method, url: impl Into<String>) -> Self {
        Request {
            method,
            url: url.into(),
            headers: Vec::new(),
            body: Vec::new(),
        }
    }

    pub fn get(url: impl Into<String>) -> Self {
        Self::new(Method::Get, url)
    }

    pub fn post(url: impl Into<String>) -> Self {
        Self::new(Method::Post, url)
    }

    /// Adds a header. hedjr refuses a request that sets `Host`, `User-Agent`,
    /// or a header about the connection or a proxy.
    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    pub fn body(mut self, body: impl Into<Vec<u8>>) -> Self {
        self.body = body.into();
        self
    }
}

/// The answer to a [`Request`], at most 1 MB.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn new(status: u16, body: impl Into<Vec<u8>>) -> Self {
        Response {
            status,
            headers: Vec::new(),
            body: body.into(),
        }
    }

    /// Whether the status is from 200 to 299.
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// The first header with this name, in any case.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// The body as text, with anything that isn't UTF-8 replaced.
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// Why there is no answer. It turns into the `String` of
/// [`Notifier::send`] with `?`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpError {
    /// The address isn't one the user agreed to, or a limit was reached.
    Refused(String),
    /// No connection, no valid certificate, or an answer that is too long.
    Failed(String),
    TimedOut,
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HttpError::Refused(reason) => write!(f, "hedjr refused the request: {reason}"),
            HttpError::Failed(reason) => write!(f, "could not reach the server: {reason}"),
            HttpError::TimedOut => f.write_str("the server didn't answer in time"),
        }
    }
}

impl std::error::Error for HttpError {}

impl From<HttpError> for String {
    fn from(error: HttpError) -> Self {
        error.to_string()
    }
}

/// Gives the answers a test chose, in order, and keeps the requests. Nothing
/// is sent.
///
/// ```
/// use hedjr_plugin_sdk::{HttpClient, Request, Response, TestClient};
///
/// let http = TestClient::new([Ok(Response::new(403, "no access"))]);
/// let response = http.send(Request::get("https://api.example.com")).unwrap();
/// assert!(!response.is_success());
/// assert_eq!(http.requests()[0].url, "https://api.example.com");
/// ```
pub struct TestClient {
    answers: RefCell<VecDeque<Result<Response, HttpError>>>,
    requests: RefCell<Vec<Request>>,
}

impl TestClient {
    pub fn new(answers: impl IntoIterator<Item = Result<Response, HttpError>>) -> Self {
        TestClient {
            answers: RefCell::new(answers.into_iter().collect()),
            requests: RefCell::default(),
        }
    }

    /// The requests made so far.
    pub fn requests(&self) -> Vec<Request> {
        self.requests.borrow().clone()
    }
}

impl HttpClient for TestClient {
    /// Panics when there are more requests than answers.
    fn send(&self, request: Request) -> Result<Response, HttpError> {
        self.requests.borrow_mut().push(request);
        self.answers
            .borrow_mut()
            .pop_front()
            .expect("the plugin made more requests than the test has answers for")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Example;

    impl Notifier for Example {
        fn send(
            message: &Message,
            settings: &Settings,
            http: &dyn HttpClient,
        ) -> Result<(), String> {
            let server = settings.get("server").ok_or("no server")?;
            let request = Request::post(format!("{server}/send"))
                .header("Title", &message.title)
                .body(message.text.as_str());
            let response = http.send(request)?;
            if response.is_success() {
                Ok(())
            } else {
                Err(format!("refused with status {}", response.status))
            }
        }
    }

    fn send(answer: Result<Response, HttpError>) -> (Result<(), String>, Vec<Request>) {
        let http = TestClient::new([answer]);
        let message = Message {
            title: "[Household] Food is over budget".to_string(),
            text: "Overspent by EUR 12.50.".to_string(),
            label: "Budget".to_string(),
            emoji: "🚨".to_string(),
            priority: Priority::High,
        };
        let settings = Settings::new([("server", "https://api.example.com")]);
        (Example::send(&message, &settings, &http), http.requests())
    }

    #[test]
    fn a_test_sees_the_request_a_plugin_makes() {
        let (result, requests) = send(Ok(Response::new(200, "")));
        assert_eq!(result, Ok(()));
        assert_eq!(
            requests,
            [Request {
                method: Method::Post,
                url: "https://api.example.com/send".to_string(),
                headers: vec![(
                    "Title".to_string(),
                    "[Household] Food is over budget".to_string()
                )],
                body: b"Overspent by EUR 12.50.".to_vec(),
            }]
        );
    }

    #[test]
    fn a_test_chooses_the_answer() {
        let (result, _) = send(Ok(Response::new(403, "")));
        assert_eq!(result, Err("refused with status 403".to_string()));
        let (result, _) = send(Err(HttpError::TimedOut));
        assert_eq!(result, Err("the server didn't answer in time".to_string()));
    }

    #[test]
    fn headers_are_found_in_any_case() {
        let mut response = Response::new(302, "");
        response.headers.push(("location".into(), "/a".into()));
        assert_eq!(response.header("Location"), Some("/a"));
        assert!(!response.is_success());
    }
}
