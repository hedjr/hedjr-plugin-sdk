use {
    super::*,
    crate::test_server::{Reply, Server},
    std::{
        io::{Read, Write},
        net::TcpListener,
        sync::atomic::{AtomicUsize, Ordering},
    },
};

fn server(url: &str, from_manifest: bool) -> AllowedServer {
    AllowedServer {
        url: Url::parse(url).unwrap(),
        from_manifest,
    }
}

fn fixed(url: &str) -> Access {
    Access::new(vec![server(url, true)], TOTAL_TIME)
}

fn entered(url: &str) -> Access {
    Access::new(vec![server(url, false)], TOTAL_TIME)
}

/// `access` in which every name leads to these addresses, one list per lookup.
fn leading_to(mut access: Access, answers: &[&[&str]]) -> (Access, Arc<AtomicUsize>) {
    let answers: Vec<Vec<IpAddr>> = answers
        .iter()
        .map(|list| list.iter().map(|ip| ip.parse().unwrap()).collect())
        .collect();
    let count = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&count);
    access.lookup = Arc::new(move |_| {
        let index = counted.fetch_add(1, Ordering::SeqCst);
        Ok(answers[index.min(answers.len() - 1)].clone())
    });
    (access, count)
}

fn get(url: &str) -> Request {
    Request {
        method: Method::GET,
        url: url.to_string(),
        headers: Vec::new(),
        body: Vec::new(),
    }
}

fn accepts(access: &Access, url: &str) -> bool {
    match access.check_url(url) {
        Ok(_) => true,
        Err(RequestError::Refused(_)) => false,
        Err(e) => panic!("{e:?}"),
    }
}

fn kind(ip: &str) -> AddressKind {
    AddressKind::of(ip.parse().unwrap())
}

#[test]
fn addresses_are_told_apart() {
    use AddressKind::*;
    for (ip, expected) in [
        ("93.184.216.34", Public),
        ("100.63.255.255", Public),
        ("172.32.0.1", Public),
        ("2606:4700::1111", Public),
        ("10.0.0.1", Private),
        ("172.16.0.1", Private),
        ("172.31.255.255", Private),
        ("192.168.1.1", Private),
        ("127.0.0.1", Private),
        ("100.64.0.1", Private),
        ("100.127.255.255", Private),
        ("::1", Private),
        ("fd00::1", Private),
        ("169.254.169.254", LinkLocal),
        ("fe80::1", LinkLocal),
        ("0.0.0.0", Reserved),
        ("224.0.0.1", Reserved),
        ("240.0.0.1", Reserved),
        ("255.255.255.255", Reserved),
        ("192.0.2.1", Reserved),
        ("198.18.0.1", Reserved),
        ("::", Reserved),
        ("ff02::1", Reserved),
        ("2001:db8::1", Reserved),
        ("2001::1", Reserved),
        ("fec0::1", Reserved),
        // IPv4 written as IPv6.
        ("::ffff:93.184.216.34", Public),
        ("::ffff:127.0.0.1", Private),
        ("::ffff:169.254.169.254", LinkLocal),
        ("::127.0.0.1", Private),
        ("64:ff9b::93.184.216.34", Public),
        ("64:ff9b::192.168.1.1", Private),
        ("64:ff9b::169.254.169.254", LinkLocal),
        ("2002:a9fe:a9fe::1", LinkLocal),
        ("::ffff:0.0.0.0", Reserved),
    ] {
        assert_eq!(kind(ip), expected, "{ip}");
    }
}

#[test]
fn what_an_address_may_be_depends_on_who_chose_the_server() {
    use AddressKind::*;
    for (kind, manifest, user) in [
        (Public, true, true),
        (Private, false, true),
        (LinkLocal, false, false),
        (Reserved, false, false),
    ] {
        assert_eq!(is_allowed(kind, true), manifest, "{kind:?}");
        assert_eq!(is_allowed(kind, false), user, "{kind:?}");
    }
}

#[test]
fn only_the_exact_server_is_accepted() {
    let access = fixed("https://api.example.com");
    for url in [
        "https://api.example.com",
        "https://api.example.com/send?a=b",
        "https://api.example.com:443/send",
        "https://API.Example.COM/send",
    ] {
        assert!(accepts(&access, url), "{url}");
    }
    for url in [
        "http://api.example.com/",
        "https://api.example.com:8443/",
        "https://example.com/",
        "https://files.api.example.com/",
        "https://api.example.com./",
        "https://api.example.com@evil.example/",
        "https://me:secret@api.example.com/",
        "https://api.example.com.evil.example/",
        "https://evil.example/https://api.example.com/",
        "https://evil.example\\@api.example.com/",
        "file:///etc/passwd",
        "data:text/plain,x",
        "api.example.com",
        "",
    ] {
        assert!(!accepts(&access, url), "{url}");
    }
}

#[test]
fn the_users_server_replaces_the_default() {
    let own = entered("https://ntfy.example.com");
    assert!(accepts(&own, "https://ntfy.example.com/topic"));
    assert!(!accepts(&own, "https://ntfy.example.com:8443/topic"));
    assert!(!accepts(&own, "https://ntfy.sh/"));

    let default = fixed("https://ntfy.sh");
    assert!(accepts(&default, "https://ntfy.sh/topic"));
    assert!(!accepts(&default, "https://ntfy.example.com/"));

    let local = entered("http://nas:8080/ntfy");
    assert!(accepts(&local, "http://NAS:8080/other"));
    assert!(!accepts(&local, "http://nas/"));
}

#[test]
fn a_refused_url_is_not_repeated_in_full() {
    let mut access = fixed("https://api.example.com");
    let error = access
        .send(get("https://evil.example/bot-secret"))
        .unwrap_err();
    assert_eq!(
        error,
        RequestError::Refused("https://evil.example isn't one of the plugin's servers".into())
    );
}

#[test]
fn headers_that_are_not_the_plugins_to_set_are_refused() {
    for name in [
        "Host",
        "Content-Length",
        "Transfer-Encoding",
        "Connection",
        "Keep-Alive",
        "TE",
        "Trailer",
        "Upgrade",
        "User-Agent",
        "Forwarded",
        "Via",
        "Proxy-Authorization",
        "Proxy-Connection",
        "X-Forwarded-Host",
    ] {
        let error = check_headers(&[(name.to_string(), "other.example.com".to_string())]);
        assert!(matches!(error, Err(RequestError::Refused(_))), "{name}");
    }
    for (name, value) in [("A B", "x"), ("", "x"), ("X-A", "a\r\nHost: b")] {
        let error = check_headers(&[(name.to_string(), value.to_string())]);
        assert!(matches!(error, Err(RequestError::Refused(_))), "{name:?}");
    }
    let headers = [("Title", "Café 🚨"), ("Authorization", "Bearer x")]
        .map(|(name, value)| (name.to_string(), value.to_string()));
    assert_eq!(check_headers(&headers).unwrap().len(), 2);
}

#[test]
fn a_manifests_server_never_leads_to_a_private_address() {
    for addresses in [
        &["127.0.0.1"][..],
        &["192.168.1.1"],
        &["::ffff:10.0.0.1"],
        &["169.254.169.254"],
        &["93.184.216.34", "192.168.1.1"],
    ] {
        let (mut access, _) = leading_to(fixed("https://api.example.com"), &[addresses]);
        let error = access.send(get("https://api.example.com/")).unwrap_err();
        assert!(
            matches!(error, RequestError::Refused(_)),
            "{addresses:?}: {error:?}"
        );
    }
}

#[test]
fn a_users_server_never_leads_to_a_link_local_address() {
    let error = entered("http://169.254.169.254")
        .send(get("http://169.254.169.254/latest"))
        .unwrap_err();
    assert!(matches!(error, RequestError::Refused(_)), "{error:?}");
    let error = entered("http://[::ffff:169.254.169.254]")
        .send(get("http://[::ffff:169.254.169.254]/"))
        .unwrap_err();
    assert!(matches!(error, RequestError::Refused(_)), "{error:?}");

    let (mut access, _) = leading_to(entered("http://metadata"), &[&["169.254.169.254"]]);
    let error = access.send(get("http://metadata/")).unwrap_err();
    assert!(matches!(error, RequestError::Refused(_)), "{error:?}");

    // Only the address that passed is left.
    let (access, _) = leading_to(entered("http://nas"), &[&["fe80::1", "192.168.1.2"]]);
    let url = Url::parse("http://nas/").unwrap();
    let allowed = access
        .check_addresses(&url, false, access.deadline)
        .unwrap();
    assert_eq!(allowed, ["192.168.1.2".parse::<IpAddr>().unwrap()]);
}

#[test]
fn a_name_is_looked_up_once_and_that_address_is_used() {
    let local = Server::start(|_| Reply::ok("hello"));
    let port = local.base.rsplit(':').next().unwrap();
    let base = format!("http://name.example:{port}");
    // A second lookup would lead somewhere else.
    let (mut access, count) = leading_to(entered(&base), &[&["127.0.0.1"], &["10.255.255.1"]]);
    let response = access.send(get(&format!("{base}/a"))).unwrap();
    assert_eq!(response.body, b"hello");
    assert_eq!(count.load(Ordering::SeqCst), 1);
    assert_eq!(local.requests(), ["/a"]);
}

#[test]
fn an_unknown_name_fails_and_a_slow_lookup_times_out() {
    let mut access = entered("http://nowhere");
    access.lookup = Arc::new(|_| Ok(Vec::new()));
    assert_eq!(
        access.send(get("http://nowhere/")).unwrap_err(),
        RequestError::Failed("there is no server called nowhere".to_string())
    );
    access.request_time = Duration::from_millis(50);
    access.lookup = Arc::new(|_| {
        std::thread::sleep(Duration::from_secs(5));
        Ok(Vec::new())
    });
    let started = Instant::now();
    assert_eq!(
        access.send(get("http://nowhere/")).unwrap_err(),
        RequestError::TimedOut
    );
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[test]
fn a_redirect_is_the_answer() {
    let other = Server::start(|_| Reply::ok("never"));
    let target = other.base.clone();
    let local = Server::start(move |_| Reply::redirect(&target));
    let response = entered(&local.base).send(get(&local.base)).unwrap();
    assert_eq!(response.status, 302);
    let location = response.headers.iter().find(|(name, _)| name == "location");
    assert_eq!(location.unwrap().1, other.base);
    assert!(other.requests().is_empty());
}

#[test]
fn a_server_that_never_answers_is_given_up_on() {
    let local = Server::start(|_| Reply::silent());
    let mut access = entered(&local.base);
    access.request_time = Duration::from_millis(300);
    assert!(!access.timed_out());
    let started = Instant::now();
    let error = access.send(get(&local.base)).unwrap_err();
    assert_eq!(error, RequestError::TimedOut);
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(access.timed_out());
}

/// A server that starts an answer and then sends `chunk` forever.
fn endless(chunk: Vec<u8>, pause: Duration) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        // The request, or this would answer before there is one.
        let _ = stream.read(&mut [0; 4096]);
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
        while stream.write_all(&chunk).is_ok() {
            std::thread::sleep(pause);
        }
    });
    base
}

#[test]
fn an_endless_answer_is_cut_off() {
    let base = endless(vec![b'x'; 64 * 1024], Duration::ZERO);
    let error = entered(&base).send(get(&base)).unwrap_err();
    assert_eq!(
        error,
        RequestError::Failed("the answer is larger than 1 MB".to_string())
    );

    // A slow one never reaches that, but the time limit counts for all of it.
    let base = endless(b"x".to_vec(), Duration::from_millis(20));
    let mut access = entered(&base);
    access.request_time = Duration::from_millis(500);
    assert_eq!(access.send(get(&base)).unwrap_err(), RequestError::TimedOut);
}

#[test]
fn an_eleventh_request_is_refused() {
    let local = Server::start(|_| Reply::ok("ok"));
    let mut access = entered(&local.base);
    for _ in 0..10 {
        access.send(get(&local.base)).unwrap();
    }
    let error = access.send(get(&local.base)).unwrap_err();
    assert!(matches!(error, RequestError::Refused(_)), "{error:?}");
    assert_eq!(local.requests().len(), 10);
}

#[test]
fn a_request_over_the_limit_or_after_the_deadline_is_not_made() {
    let local = Server::start(|_| Reply::ok("ok"));
    let mut access = entered(&local.base);
    let large = Request {
        method: Method::POST,
        body: vec![0; MAX_BYTES],
        ..get(&local.base)
    };
    let error = access.send(large).unwrap_err();
    assert!(matches!(error, RequestError::Refused(_)), "{error:?}");

    access.deadline = Instant::now();
    assert_eq!(
        access.send(get(&local.base)).unwrap_err(),
        RequestError::TimedOut
    );
    assert!(local.requests().is_empty());
}
