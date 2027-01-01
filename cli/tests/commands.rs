//! Runs the tool on a real plugin, the hostile test plugin of `host`.

#[path = "../../tests/support/server.rs"]
mod server;

use {
    serde_json::{json, Value},
    server::{Reply, Server},
    std::{
        fs,
        path::{Path, PathBuf},
        process::{Command, Output},
        sync::atomic::{AtomicUsize, Ordering},
    },
};

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../host/tests/fixtures/test-hostile"
);

const NOTIFIER: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../host/tests/fixtures/test-notifier/plugin.wasm"
);

const PRICES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../host/tests/fixtures/test-prices/plugin.wasm"
);

const HTTP_IMPORTER: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../host/tests/fixtures/test-http-importer/plugin.wasm"
);

/// An empty folder of its own for a test.
fn folder() -> PathBuf {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "hedjr-plugin-commands-{}-{}",
        std::process::id(),
        COUNT.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// A folder with a built plugin and an author's file, with `changes` made to
/// it: a new value for a field, or null to leave it out.
fn project(changes: Value) -> PathBuf {
    let dir = folder();
    fs::copy(format!("{FIXTURE}/plugin.wasm"), dir.join("built.wasm")).unwrap();
    let mut manifest = json!({
        "id": "my-bank",
        "name": "My Bank",
        "version": "1.1.0",
        "description": "Reads My Bank",
        "author": "Alex",
        "license": "MIT",
    });
    for (field, value) in changes.as_object().unwrap() {
        let fields = manifest.as_object_mut().unwrap();
        if value.is_null() {
            fields.remove(field);
        } else {
            fields.insert(field.clone(), value.clone());
        }
    }
    fs::write(dir.join("hedjr-plugin.json"), manifest.to_string()).unwrap();
    dir
}

/// As [`project`], with the built plugin `wasm` and these settings.
fn with_network(wasm: &str, settings: Value) -> PathBuf {
    let dir = project(json!({"settings": settings}));
    fs::copy(wasm, dir.join("built.wasm")).unwrap();
    dir
}

fn notifier(settings: Value) -> PathBuf {
    with_network(NOTIFIER, settings)
}

fn price_plugin() -> PathBuf {
    with_network(PRICES, price_settings())
}

fn price_settings() -> Value {
    json!([
        {"key": "server", "type": "server", "default": "https://api.example.com",
         "editable": false},
        {"key": "key", "label": "API key", "type": "secret", "required": true},
    ])
}

fn bot_settings() -> Value {
    json!([
        {"key": "server", "type": "server", "default": "https://api.example.com",
         "editable": false},
        {"key": "chat", "label": "Chat ID", "type": "text", "required": true},
        {"key": "token", "label": "Bot token", "type": "secret"},
    ])
}

fn command(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_hedjr-plugin"));
    command
        .args(args)
        .current_dir(dir)
        .env("HOME", dir.join("home"))
        .env_remove("XDG_DATA_HOME")
        .env_remove("HEDJR_LOCAL_PLUGINS_DIR");
    command
}

fn output(command: &mut Command) -> (bool, String, String) {
    let Output {
        status,
        stdout,
        stderr,
    } = command.output().unwrap();
    (
        status.success(),
        String::from_utf8(stdout).unwrap(),
        String::from_utf8(stderr).unwrap(),
    )
}

fn succeeds(dir: &Path, args: &[&str]) -> String {
    let (ok, stdout, stderr) = output(&mut command(dir, args));
    assert!(ok, "{args:?}: {stderr}");
    stdout
}

fn fails(dir: &Path, args: &[&str]) -> String {
    let (ok, stdout, stderr) = output(&mut command(dir, args));
    assert!(!ok, "{args:?}: {stdout}");
    stderr
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

const PACKAGE: [&str; 4] = ["package", "built.wasm", "--out", "out/dist"];

#[test]
fn version_names_the_plugin_api() {
    let version = succeeds(&folder(), &["--version"]);
    assert_eq!(
        version.trim(),
        format!(
            "hedjr-plugin {} (plugin api 0.1)",
            env!("CARGO_PKG_VERSION")
        )
    );
}

#[test]
fn package_writes_both_files_and_leaves_the_authors_alone() {
    let dir = project(json!({}));
    let before = fs::read(dir.join("hedjr-plugin.json")).unwrap();
    succeeds(&dir, &PACKAGE);

    let dist = dir.join("out/dist");
    assert_eq!(names(&dist), ["hedjr-plugin.json", "plugin.wasm"]);
    assert_eq!(
        fs::read(dist.join("plugin.wasm")).unwrap(),
        fs::read(dir.join("built.wasm")).unwrap()
    );
    let manifest: Value =
        serde_json::from_slice(&fs::read(dist.join("hedjr-plugin.json")).unwrap()).unwrap();
    let fixture: Value =
        serde_json::from_slice(&fs::read(format!("{FIXTURE}/hedjr-plugin.json")).unwrap()).unwrap();
    assert_eq!(
        manifest,
        json!({
            "schema": 1, "id": "my-bank", "name": "My Bank", "version": "1.1.0",
            "description": "Reads My Bank", "author": "Alex", "license": "MIT",
            "api": "0.1", "kind": "transactions", "sha256": fixture["sha256"],
        })
    );
    assert_eq!(fs::read(dir.join("hedjr-plugin.json")).unwrap(), before);

    // Again, over the files of the last time.
    succeeds(&dir, &PACKAGE);
    assert_eq!(names(&dist), ["hedjr-plugin.json", "plugin.wasm"]);
}

#[test]
fn package_writes_nothing_when_a_check_fails() {
    for (changes, expected) in [
        (json!({"description": null}), "'description' is required"),
        (json!({"description": " "}), "'description' is required"),
        (json!({"licence": "MIT"}), "'licence'"),
        (json!({"version": "1.1"}), "not a valid version"),
        (json!({"id": "ofx"}), "core plugin"),
        (json!({"id": "ntfy"}), "core plugin"),
        (json!({"id": "yahoo-prices"}), "core plugin"),
        (json!({"settings": bot_settings()}), "imports transactions"),
    ] {
        let dir = project(changes);
        let error = fails(&dir, &PACKAGE);
        assert!(error.contains(expected), "{error}");
        assert!(!dir.join("out").exists());
    }

    let dir = project(json!({}));
    fs::write(dir.join("built.wasm"), "not a plugin").unwrap();
    fails(&dir, &PACKAGE);
    assert!(!dir.join("out").exists());
}

#[test]
fn package_can_expect_a_version() {
    let dir = project(json!({}));
    let mut args = PACKAGE.to_vec();
    args.extend(["--expect-version", "1.2.0"]);
    let error = fails(&dir, &args);
    assert!(
        error.contains("1.2.0") && error.contains("1.1.0"),
        "{error}"
    );
    assert!(!dir.join("out").exists());

    *args.last_mut().unwrap() = "1.1.0";
    succeeds(&dir, &args);
}

#[test]
fn package_accepts_a_core_id_only_when_told_to() {
    let mut args = PACKAGE.to_vec();
    args.push("--allow-core");
    for id in ["ofx", "ntfy", "yahoo-prices"] {
        succeeds(&project(json!({"id": id})), &args);
    }
}

#[test]
fn package_keeps_the_settings_of_a_notification_plugin() {
    let dir = notifier(bot_settings());
    succeeds(&dir, &PACKAGE);
    let manifest: Value =
        serde_json::from_slice(&fs::read(dir.join("out/dist/hedjr-plugin.json")).unwrap()).unwrap();
    assert_eq!(manifest["kind"], "notifications");
    assert_eq!(manifest["settings"], bot_settings());
}

#[test]
fn package_needs_a_server_for_a_plugin_with_network_access() {
    for wasm in [NOTIFIER, PRICES] {
        for settings in [json!([]), json!([bot_settings()[1]])] {
            let dir = with_network(wasm, settings);
            let error = fails(&dir, &PACKAGE);
            assert!(error.contains("couldn't connect to anything"), "{error}");
            assert!(!dir.join("out").exists());
        }
    }
}

#[test]
fn package_keeps_the_settings_of_a_price_plugin() {
    let dir = price_plugin();
    succeeds(&dir, &PACKAGE);
    let manifest: Value =
        serde_json::from_slice(&fs::read(dir.join("out/dist/hedjr-plugin.json")).unwrap()).unwrap();
    assert_eq!(manifest["kind"], "prices");
    assert_eq!(manifest["settings"], price_settings());
}

#[test]
fn validate_prints_what_a_price_plugin_connects_to_and_asks_for() {
    let output = succeeds(&price_plugin(), &["validate", "built.wasm"]);
    for line in [
        "kind         prices\n",
        "connects to  api.example.com\n",
        "setting      server (server, fixed, default \"https://api.example.com\")\n",
        "setting      key (secret, required): API key\n",
    ] {
        assert!(output.contains(line), "{line}{output}");
    }
    assert!(!output.contains("files "), "{output}");
}

#[test]
fn validate_prints_what_a_notification_plugin_connects_to_and_asks_for() {
    let output = succeeds(&notifier(bot_settings()), &["validate", "built.wasm"]);
    for line in [
        "kind         notifications\n",
        "connects to  api.example.com\n",
        "setting      server (server, fixed, default \"https://api.example.com\")\n",
        "setting      chat (text, required): Chat ID\n",
        "setting      token (secret): Bot token\n",
    ] {
        assert!(output.contains(line), "{line}{output}");
    }
    assert!(!output.contains("files "), "{output}");

    let own = json!([{"key": "server", "label": "Server", "type": "server"}]);
    let output = succeeds(&notifier(own), &["validate", "built.wasm"]);
    assert!(
        output.contains("connects to  a server the user enters\n"),
        "{output}"
    );
}

#[test]
fn validate_prints_the_same_as_before_for_an_importer() {
    let output = succeeds(&project(json!({})), &["validate", "built.wasm"]);
    let labels: Vec<&str> = output
        .lines()
        .take_while(|line| !line.is_empty())
        .map(|line| line.split_whitespace().next().unwrap())
        .collect();
    assert_eq!(
        labels,
        [
            "id",
            "name",
            "version",
            "author",
            "description",
            "license",
            "kind",
            "sha256",
            "files",
            "option"
        ]
    );
}

#[test]
fn an_importer_that_wants_web_requests_is_refused() {
    let dir = project(json!({}));
    fs::copy(HTTP_IMPORTER, dir.join("built.wasm")).unwrap();
    let error = fails(&dir, &["validate", "built.wasm"]);
    assert!(
        error.contains("only a notification plugin or a price plugin can do"),
        "{error}"
    );
}

#[test]
fn package_accepts_any_licence_but_not_none() {
    succeeds(&project(json!({"license": "Proprietary"})), &PACKAGE);
    let error = fails(&project(json!({"license": null})), &PACKAGE);
    assert!(error.contains("'license' is required"), "{error}");
}

#[test]
fn package_never_replaces_the_authors_file() {
    let dir = project(json!({}));
    let error = fails(&dir, &["package", "built.wasm", "--out", "."]);
    assert!(error.contains("would replace your own"), "{error}");
    assert_eq!(names(&dir), ["built.wasm", "hedjr-plugin.json"]);
}

#[test]
fn validate_checks_the_file_the_details_and_the_licence() {
    let output = succeeds(&project(json!({})), &["validate", "built.wasm"]);
    assert!(
        output.contains("My Bank") && output.contains("OK:"),
        "{output}"
    );

    for (changes, expected) in [
        (json!({"license": null}), "'license' is required"),
        (json!({"license": "CC-BY-NC-4.0"}), "OSI-approved"),
        (json!({"license": "MIT AND CC-BY-NC-4.0"}), "OSI-approved"),
        (json!({"license": "My Licence"}), "'My Licence'"),
        (json!({"description": ""}), "'description' is required"),
        (json!({"id": "ynab-csv"}), "core plugin"),
    ] {
        let error = fails(&project(changes), &["validate", "built.wasm"]);
        assert!(error.contains(expected), "{error}");
    }
    for license in ["GPL-3.0-or-later", "MIT OR CC-BY-NC-4.0"] {
        succeeds(
            &project(json!({"license": license})),
            &["validate", "built.wasm"],
        );
    }
}

#[test]
fn show_prints_one_field() {
    let dir = project(json!({}));
    assert_eq!(succeeds(&dir, &["show", "version"]), "1.1.0\n");
    assert_eq!(succeeds(&dir, &["show", "name"]), "My Bank\n");
    fails(&dir, &["show", "sha256"]);
    fails(&folder(), &["show", "version"]);
}

mod dev {
    use super::*;

    const BOTH: [&str; 2] = ["hedjr-plugin.json", "plugin.wasm"];

    #[test]
    fn uses_the_folder_given() {
        let dir = project(json!({"license": "Proprietary"}));
        succeeds(&dir, &["dev", "built.wasm", "local plugins"]);
        assert_eq!(names(&dir.join("local plugins/my-bank")), BOTH);
    }

    #[test]
    fn or_else_the_one_set() {
        let dir = project(json!({}));
        let set = dir.join("set");
        let (ok, _, stderr) =
            output(command(&dir, &["dev", "built.wasm"]).env("HEDJR_LOCAL_PLUGINS_DIR", &set));
        assert!(ok, "{stderr}");
        assert_eq!(names(&set.join("my-bank")), BOTH);

        // The argument comes first.
        let (ok, _, _) = output(
            command(&dir, &["dev", "built.wasm", "given"])
                .env("HEDJR_LOCAL_PLUGINS_DIR", dir.join("unused")),
        );
        assert!(ok);
        assert!(dir.join("given/my-bank").is_dir());
        assert!(!dir.join("unused").exists());
    }

    #[test]
    fn or_else_the_desktop_apps_when_it_exists() {
        let dir = project(json!({}));
        let app = if cfg!(target_os = "macos") {
            dir.join("home/Library/Application Support/hedjr/local-plugins")
        } else {
            dir.join("home/.local/share/hedjr/local-plugins")
        };
        let error = fails(&dir, &["dev", "built.wasm"]);
        assert!(
            error.contains("HEDJR_LOCAL_PLUGINS_DIR") && error.contains("<folder>"),
            "{error}"
        );
        assert!(!dir.join("home").exists());

        fs::create_dir_all(&app).unwrap();
        succeeds(&dir, &["dev", "built.wasm"]);
        assert_eq!(names(&app.join("my-bank")), BOTH);
    }

    #[test]
    fn refuses_a_core_plugins_id() {
        let dir = project(json!({"id": "ofx"}));
        let error = fails(&dir, &["dev", "built.wasm", "local"]);
        assert!(error.contains("package --allow-core"), "{error}");
        assert!(!dir.join("local").exists());
    }

    #[test]
    fn keeps_the_earlier_build_after_a_failure() {
        let dir = project(json!({}));
        succeeds(&dir, &["dev", "built.wasm", "local"]);
        let read = |name: &str| fs::read(dir.join("local/my-bank").join(name)).unwrap();
        let before = BOTH.map(read);
        fs::write(dir.join("built.wasm"), "broken").unwrap();
        fails(&dir, &["dev", "built.wasm", "local"]);
        assert_eq!(BOTH.map(read), before);
        assert_eq!(names(&dir.join("local/my-bank")), BOTH);
    }
}

mod check_url {
    use super::*;

    /// A Forgejo-like server with a release of a project with `changes`, whose
    /// published manifest is passed through `edit`.
    fn publish(changes: Value, edit: impl FnOnce(&mut Value)) -> Server {
        publish_from(project(changes), edit)
    }

    fn publish_from(dir: PathBuf, edit: impl FnOnce(&mut Value)) -> Server {
        let mut args = PACKAGE.to_vec();
        args.push("--allow-core");
        succeeds(&dir, &args);
        let mut manifest: Value =
            serde_json::from_slice(&fs::read(dir.join("out/dist/hedjr-plugin.json")).unwrap())
                .unwrap();
        edit(&mut manifest);
        let wasm = fs::read(dir.join("built.wasm")).unwrap();
        Server::start(move |path| match path {
            "/you/plugin/releases/download/latest/hedjr-plugin.json" => {
                Reply::ok(manifest.to_string())
            }
            "/you/plugin/releases/download/1.1.0/plugin.wasm" => Reply::ok(wasm.clone()),
            _ => Reply::status(404),
        })
    }

    fn url(server: &Server) -> String {
        format!("{}/you/plugin", server.base)
    }

    #[test]
    fn accepts_a_valid_plugin() {
        let server = publish(json!({}), |_| {});
        let output = succeeds(&folder(), &["check-url", &url(&server)]);
        assert!(
            output.contains("My Bank") && output.contains("OK:"),
            "{output}"
        );

        let output = succeeds(
            &folder(),
            &["check-url", &format!("{}/", url(&server)), "--json"],
        );
        let details: Value = serde_json::from_str(&output).unwrap();
        let sha256 = &details["sha256"];
        assert_eq!(sha256.as_str().unwrap().len(), 64);
        assert_eq!(
            details,
            json!({
                "url": url(&server), "version": "1.1.0", "sha256": sha256, "id": "my-bank",
                "name": "My Bank", "author": "Alex", "description": "Reads My Bank",
                "kind": "transactions", "license": "MIT",
            })
        );
    }

    #[test]
    fn prints_the_settings_of_a_notification_plugin() {
        let server = publish_from(notifier(bot_settings()), |_| {});
        let output = succeeds(&folder(), &["check-url", &url(&server)]);
        assert!(output.contains("connects to  api.example.com"), "{output}");
        assert!(output.contains("token (secret): Bot token"), "{output}");

        let output = succeeds(&folder(), &["check-url", &url(&server), "--json"]);
        let details: Value = serde_json::from_str(&output).unwrap();
        assert_eq!(details["kind"], "notifications");
        assert_eq!(details["settings"], bot_settings());
    }

    #[test]
    fn prints_the_settings_of_a_price_plugin() {
        let server = publish_from(price_plugin(), |_| {});
        let output = succeeds(&folder(), &["check-url", &url(&server)]);
        assert!(output.contains("connects to  api.example.com"), "{output}");
        assert!(
            output.contains("key (secret, required): API key"),
            "{output}"
        );

        let output = succeeds(&folder(), &["check-url", &url(&server), "--json"]);
        let details: Value = serde_json::from_str(&output).unwrap();
        assert_eq!(details["kind"], "prices");
        assert_eq!(details["settings"], price_settings());
    }

    #[test]
    fn can_expect_a_version() {
        let server = publish(json!({}), |_| {});
        succeeds(
            &folder(),
            &["check-url", &url(&server), "--expect-version", "1.1.0"],
        );
        let error = fails(
            &folder(),
            &[
                "check-url",
                &url(&server),
                "--expect-version",
                "1.0.5",
                "--json",
            ],
        );
        assert!(
            error.contains("1.0.5") && error.contains("1.1.0"),
            "{error}"
        );
    }

    #[test]
    fn refuses_what_a_server_would_and_what_cannot_be_listed() {
        for (changes, edit, expected) in [
            (
                json!({}),
                json!({"sha256": "0".repeat(64)}),
                "doesn't match its manifest",
            ),
            (json!({}), json!({"kind": "trades"}), "imports trades"),
            (json!({}), json!({"api": "0.2"}), "needs plugin api 0.2"),
            (json!({"id": "ofx"}), json!({}), "core plugin"),
            (
                json!({"license": "CC-BY-NC-4.0"}),
                json!({}),
                "OSI-approved",
            ),
            (
                json!({"license": "MIT AND CC-BY-NC-4.0"}),
                json!({}),
                "OSI-approved",
            ),
            (json!({"license": "My Licence"}), json!({}), "'My Licence'"),
        ] {
            let server = publish(changes, |manifest| {
                for (field, value) in edit.as_object().unwrap() {
                    manifest[field] = value.clone();
                }
            });
            let error = fails(&folder(), &["check-url", &url(&server)]);
            assert!(error.contains(expected), "{expected}: {error}");
        }
        for license in ["GPL-3.0-or-later", "MIT OR CC-BY-NC-4.0"] {
            let server = publish(json!({"license": license}), |_| {});
            succeeds(&folder(), &["check-url", &url(&server)]);
        }
    }

    #[test]
    fn notices_the_authors_file_published_by_mistake() {
        let server = publish(json!({}), |manifest| {
            for field in ["schema", "api", "kind", "sha256"] {
                manifest.as_object_mut().unwrap().remove(field);
            }
        });
        let error = fails(&folder(), &["check-url", &url(&server)]);
        assert!(error.contains("hedjr-plugin package"), "{error}");
    }

    #[test]
    fn needs_a_manifest_with_a_licence() {
        let server = publish(json!({}), |manifest| {
            manifest.as_object_mut().unwrap().remove("license");
        });
        let error = fails(&folder(), &["check-url", &url(&server)]);
        assert!(error.contains("'license' is required"), "{error}");
    }

    #[test]
    fn needs_a_full_secure_address() {
        let error = fails(&folder(), &["check-url", "you/hedjr-plugin-my-bank"]);
        assert!(error.contains("https://"), "{error}");
        let error = fails(&folder(), &["check-url", "http://example.com/you/plugin"]);
        assert!(error.contains("secure"), "{error}");
    }
}

#[test]
fn init_in_a_script_asks_nothing_and_creates_nothing_when_arguments_are_missing() {
    let dir = folder();
    let error = fails(&dir, &["init", "my-bank", "--name", "My Bank CSV"]);
    for argument in ["--kind", "--description", "--author"] {
        assert!(error.contains(argument), "{error}");
    }
    assert!(names(&dir).is_empty());
}

#[test]
fn init_warns_about_a_licence_that_rules_out_listing() {
    for (license, warns) in [("Proprietary", true), ("MIT", false)] {
        let dir = folder();
        let output = succeeds(
            &dir,
            &[
                "init",
                "my-bank",
                "--name=My Bank",
                "--kind=trades",
                "--description=Reads it",
                "--author=Alex",
                "--license",
                license,
            ],
        );
        assert_eq!(
            output.contains("only be run as a local plugin"),
            warns,
            "{output}"
        );
        assert!(dir.join("hedjr-plugin-my-bank/hedjr-plugin.json").is_file());
    }
}
