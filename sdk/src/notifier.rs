//! Notification plugins: sending hedjr's messages to a service.

use crate::{HttpClient, Settings};

/// A notification plugin. hedjr calls it once for each message.
pub trait Notifier {
    /// Sends one message. `http` is the only way to reach the network, and only
    /// reaches the plugin's settings of the type `server`.
    ///
    /// The error is shown to the user under Settings → Notifications, so say
    /// what they can do about it. hedjr doesn't try a message again.
    fn send(message: &Message, settings: &Settings, http: &dyn HttpClient) -> Result<(), String>;
}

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

#[cfg(test)]
mod tests {
    use {
        super::*,
        crate::{HttpError, Method, Request, Response, TestClient},
    };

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
}
