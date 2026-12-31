//! Sends hedjr's notifications to a server.
//!
//! This is a working example that posts each message as text to the server the
//! user enters. Replace the request with what your service expects, and the
//! `settings` in hedjr-plugin.json with what it needs.

use hedjr_plugin_sdk::{HttpClient, Message, Notifier, Request, Settings};

pub struct Plugin;

impl Notifier for Plugin {
    /// hedjr calls this once for each message, and shows the error to the user.
    fn send(message: &Message, settings: &Settings, http: &dyn HttpClient) -> Result<(), String> {
        // The keys are those in hedjr-plugin.json.
        let server = settings.get("server").ok_or("Enter a server first.")?;
        let text = format!("{} {}\n{}", message.emoji, message.title, message.text);

        // Requests can only go to a setting of the type `server`.
        let mut request = Request::post(server)
            .header("Content-Type", "text/plain; charset=utf-8")
            .body(text);
        if let Some(token) = settings.get("token") {
            request = request.header("Authorization", format!("Bearer {token}"));
        }

        let response = http.send(request)?;
        if response.is_success() {
            Ok(())
        } else {
            Err(format!(
                "The server refused the message with status {}.",
                response.status
            ))
        }
    }
}

hedjr_plugin_sdk::export_notifier!(Plugin);
