//! Test fixture, never bundled or published. The `mode` setting makes `send`
//! try each way around the limits of a notification plugin. An attempt that
//! fails is the error, and one that works is a success, so a test can tell.

use {
    hedjr_plugin_sdk::{HttpClient, Message, Notifier, Request, Settings},
    std::{
        net::{TcpStream, ToSocketAddrs},
        time::Duration,
    },
};

pub struct TestNotifier;

impl Notifier for TestNotifier {
    fn send(message: &Message, settings: &Settings, http: &dyn HttpClient) -> Result<(), String> {
        let server = settings.get("server").ok_or("no server")?;
        let other = settings.get_or("other", "");
        let token = settings.get_or("token", "");
        match settings.get_or("mode", "ok") {
            // Everything it was given.
            "echo" => Err(format!("{message:?} {settings:?}")),
            "request" => http
                .send(Request::get(other))
                .map(drop)
                .map_err(String::from),
            "follow" => {
                let response = http.send(Request::get(server))?;
                let location = response.header("location").ok_or("no redirect")?;
                http.send(Request::get(location))?;
                Ok(())
            }
            "host-header" => {
                http.send(Request::get(server).header("Host", other))?;
                Ok(())
            }
            "many" => {
                for _ in 0..11 {
                    http.send(Request::get(server))?;
                }
                Ok(())
            }
            "connect" => TcpStream::connect(other)
                .map(drop)
                .map_err(|e| format!("not connected: {e}")),
            "look-up" => other
                .to_socket_addrs()
                .map(drop)
                .map_err(|e| format!("not found: {e}")),
            "leak" => {
                eprintln!("the token is {token}");
                Err(format!("the token is {token}"))
            }
            // The token is where a long error is cut off.
            "leak-late" => Err(format!("{}{token}", "x".repeat(295))),
            "sleep" => {
                std::thread::sleep(Duration::from_secs(3600));
                Err("slept".to_string())
            }
            "loop" => loop {
                std::hint::black_box(());
            },
            "panic" => panic!("the token is {token}"),
            _ => {
                let request = Request::post(server)
                    .header("Title", &message.title)
                    .body(message.text.as_str());
                let response = http.send(request)?;
                if response.is_success() {
                    Ok(())
                } else {
                    Err(format!(
                        "the server refused it with status {}",
                        response.status
                    ))
                }
            }
        }
    }
}

hedjr_plugin_sdk::export_notifier!(TestNotifier);
