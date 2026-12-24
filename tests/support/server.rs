//! A tiny HTTP server on a loopback port, standing in for the hosts plugins
//! are published on. Included by the tests of `host` and `cli`.

use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    sync::{Arc, Mutex},
    time::Duration,
};

#[derive(Clone)]
pub struct Reply {
    pub status: u16,
    pub content_type: &'static str,
    pub location: Option<String>,
    pub body: Vec<u8>,
    /// Accepts the request, but never answers it.
    pub silent: bool,
}

#[allow(dead_code)]
impl Reply {
    pub fn ok(body: impl Into<Vec<u8>>) -> Self {
        Reply {
            status: 200,
            content_type: "application/octet-stream",
            location: None,
            body: body.into(),
            silent: false,
        }
    }

    pub fn status(status: u16) -> Self {
        Reply {
            status,
            ..Reply::ok("")
        }
    }

    pub fn html() -> Self {
        Reply {
            content_type: "text/html; charset=utf-8",
            ..Reply::ok("<!DOCTYPE html><title>Sign in</title>")
        }
    }

    pub fn redirect(location: &str) -> Self {
        Reply {
            location: Some(location.to_string()),
            ..Reply::status(302)
        }
    }

    pub fn silent() -> Self {
        Reply {
            silent: true,
            ..Reply::ok("")
        }
    }
}

pub struct Server {
    pub base: String,
    requests: Arc<Mutex<Vec<String>>>,
}

#[allow(dead_code)]
impl Server {
    /// Answers every request with what `answer` returns for its path.
    pub fn start(answer: impl Fn(&str) -> Reply + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let answer = Arc::new(answer);
        let seen = Arc::clone(&requests);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (answer, seen) = (Arc::clone(&answer), Arc::clone(&seen));
                std::thread::spawn(move || handle(stream, &*answer, &seen));
            }
        });
        Server { base, requests }
    }

    /// The paths requested so far.
    pub fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}

fn handle(stream: TcpStream, answer: &dyn Fn(&str) -> Reply, seen: &Mutex<Vec<String>>) {
    let mut lines = BufReader::new(&stream).lines();
    let Some(Ok(request)) = lines.next() else {
        return;
    };
    while lines
        .next()
        .is_some_and(|line| line.is_ok_and(|line| !line.is_empty()))
    {}
    let path = request.split(' ').nth(1).unwrap_or("/").to_string();
    seen.lock().unwrap().push(path.clone());

    let reply = answer(&path);
    if reply.silent {
        std::thread::sleep(Duration::from_secs(60));
        return;
    }
    let location = reply
        .location
        .map(|location| format!("Location: {location}\r\n"))
        .unwrap_or_default();
    let head = format!(
        "HTTP/1.1 {} Answer\r\nContent-Type: {}\r\nContent-Length: {}\r\n{location}Connection: close\r\n\r\n",
        reply.status,
        reply.content_type,
        reply.body.len()
    );
    let mut stream = &stream;
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&reply.body);
}
