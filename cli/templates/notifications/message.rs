//! Sends a message with answers chosen here, without WebAssembly, hedjr or a
//! network.

use {
    hedjr_plugin_sdk::{HttpError, Message, Notifier, Priority, Response, Settings, TestClient},
    @@crate@@::Plugin,
};

fn message() -> Message {
    Message {
        title: "[Household] Food:Groceries is over budget".to_string(),
        text: "Overspent by EUR 12.50.".to_string(),
        label: "Budget".to_string(),
        emoji: "🚨".to_string(),
        priority: Priority::High,
    }
}

fn settings() -> Settings {
    Settings::new([("server", "https://example.com/hook"), ("token", "secret")])
}

#[test]
fn posts_the_message_to_the_server() {
    let http = TestClient::new([Ok(Response::new(200, ""))]);
    Plugin::send(&message(), &settings(), &http).unwrap();

    let requests = http.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].url, "https://example.com/hook");
    assert_eq!(
        String::from_utf8_lossy(&requests[0].body),
        "🚨 [Household] Food:Groceries is over budget\nOverspent by EUR 12.50."
    );
    assert!(requests[0]
        .headers
        .contains(&("Authorization".to_string(), "Bearer secret".to_string())));
}

#[test]
fn says_when_the_server_refuses_the_message() {
    let http = TestClient::new([Ok(Response::new(403, "no access"))]);
    let error = Plugin::send(&message(), &settings(), &http).unwrap_err();
    assert!(error.contains("403"), "{error}");
}

#[test]
fn says_when_there_is_no_answer() {
    let http = TestClient::new([Err(HttpError::TimedOut)]);
    let error = Plugin::send(&message(), &settings(), &http).unwrap_err();
    assert!(error.contains("didn't answer"), "{error}");
}
