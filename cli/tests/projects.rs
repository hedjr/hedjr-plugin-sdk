//! Creates projects with `init`, then builds and releases them as an author
//! would. Needs the wasm32-wasip2 target, and `just` for some tests. A test
//! that lacks one of them says so and passes.

#[path = "../../tests/support/server.rs"]
mod server;

use {
    server::{Reply, Server},
    std::{
        fs,
        path::{Path, PathBuf},
        process::{Command, Output},
        sync::Mutex,
    },
};

const TOOL: &str = env!("CARGO_BIN_EXE_hedjr-plugin");

/// Projects share one target folder, so they are built one at a time.
static BUILDS: Mutex<()> = Mutex::new(());

fn run(program: &str, args: &[&str], dir: &Path) -> Output {
    let tools = Path::new(TOOL).parent().unwrap();
    let path = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths(
        std::iter::once(tools.to_path_buf()).chain(std::env::split_paths(&path)),
    )
    .unwrap();
    Command::new(program)
        .args(args)
        .current_dir(dir)
        .env("PATH", path)
        .env("CARGO_TARGET_DIR", workspace().join("target"))
        .env_remove("HEDJR_LOCAL_PLUGINS_DIR")
        // The author's own git settings, such as signing tags, don't apply.
        .env("GIT_CONFIG_GLOBAL", workspace().join("gitconfig"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap_or_else(|e| panic!("{program}: {e}"))
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn succeeds(program: &str, args: &[&str], dir: &Path) -> String {
    let output = run(program, args, dir);
    assert!(
        output.status.success(),
        "{program} {args:?}: {}",
        text(&output)
    );
    text(&output)
}

fn fails(program: &str, args: &[&str], dir: &Path) -> String {
    let output = run(program, args, dir);
    assert!(
        !output.status.success(),
        "{program} {args:?}: {}",
        text(&output)
    );
    text(&output)
}

/// The folder that holds this test run's projects. Cargo reads its settings,
/// which replace the published SDK with the one in this repository.
fn workspace() -> PathBuf {
    static CREATED: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    CREATED
        .get_or_init(|| {
            let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("projects");
            fs::create_dir_all(dir.join(".cargo")).unwrap();
            let sdk = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../sdk")
                .canonicalize()
                .unwrap();
            fs::write(
                dir.join(".cargo/config.toml"),
                format!("[patch.crates-io]\nhedjr-plugin-sdk = {{ path = {sdk:?} }}\n"),
            )
            .unwrap();
            fs::write(
                dir.join("gitconfig"),
                "[user]\nname = Alex\nemail = alex@example.com\n[init]\ndefaultBranch = main\n",
            )
            .unwrap();
            dir
        })
        .clone()
}

/// A new project called `id`, in an empty folder.
fn init(id: &str, args: &[&str]) -> PathBuf {
    let dir = workspace().join(format!("hedjr-plugin-{id}"));
    let _ = fs::remove_dir_all(&dir);
    let mut all = vec![
        "init",
        id,
        "--name=My \"Bank\"",
        "--description=Reads it",
        "--author=Alex",
    ];
    all.extend(args);
    if !args.iter().any(|argument| argument.starts_with("--kind")) {
        all.push("--kind=transactions");
    }
    succeeds(TOOL, &all, &workspace());
    dir
}

fn missing(what: &str) -> bool {
    let installed = match what {
        "wasm32-wasip2" => Command::new("rustc")
            .args(["--print", "target-libdir", "--target", what])
            .output()
            .is_ok_and(|output| Path::new(String::from_utf8_lossy(&output.stdout).trim()).is_dir()),
        program => Command::new(program).arg("--version").output().is_ok(),
    };
    if !installed {
        eprintln!("SKIPPED: this test needs {what}, which isn't installed");
    }
    !installed
}

fn set_version(project: &Path, version: &str) {
    edit(project, "hedjr-plugin.json", |text| {
        let line = text
            .lines()
            .find(|line| line.contains("\"version\""))
            .unwrap();
        text.replace(line, &format!("  \"version\": \"{version}\","))
    });
}

fn edit(project: &Path, file: &str, change: impl FnOnce(&str) -> String) {
    let path = project.join(file);
    let text = fs::read_to_string(&path).unwrap();
    fs::write(&path, change(&text)).unwrap();
}

#[test]
fn every_kind_passes_its_own_tests_and_validates() {
    if missing("wasm32-wasip2") {
        return;
    }
    let _one = BUILDS.lock().unwrap_or_else(|e| e.into_inner());
    for kind in ["transactions", "trades", "notifications", "prices"] {
        let id = format!("kind-{kind}");
        let project = init(&id, &[&format!("--kind={kind}")]);
        let tests = succeeds("cargo", &["test"], &project);
        assert!(tests.contains("3 passed"), "{tests}");
        succeeds(
            "cargo",
            &["build", "--release", "--target", "wasm32-wasip2"],
            &project,
        );
        let wasm = workspace().join(format!(
            "target/wasm32-wasip2/release/hedjr_plugin_kind_{kind}.wasm"
        ));
        let output = succeeds(TOOL, &["validate", wasm.to_str().unwrap()], &project);
        assert!(output.contains(&format!("kind         {kind}")), "{output}");
    }
}

#[test]
fn just_dev_puts_a_build_in_a_local_plugins_folder() {
    if missing("wasm32-wasip2") || missing("just") {
        return;
    }
    let _one = BUILDS.lock().unwrap_or_else(|e| e.into_inner());
    let project = init("dev-test", &[]);
    let local = workspace().join("local plugins");
    let _ = fs::remove_dir_all(&local);
    let local = local.to_str().unwrap();
    let written = Path::new(local).join("dev-test");

    // To a new folder, then to an existing one.
    for version in ["0.1.0", "0.2.0"] {
        set_version(&project, version);
        succeeds("just", &["dev", local], &project);
        let manifest = fs::read_to_string(written.join("hedjr-plugin.json")).unwrap();
        assert!(
            manifest.contains(&format!("\"version\": \"{version}\"")),
            "{manifest}"
        );
        assert!(written.join("plugin.wasm").is_file());
    }

    let before = fs::read(written.join("plugin.wasm")).unwrap();
    edit(&project, "src/lib.rs", |code| {
        format!("{code}\nthis is not Rust")
    });
    fails("just", &["dev", local], &project);
    assert_eq!(fs::read(written.join("plugin.wasm")).unwrap(), before);
}

#[test]
fn just_check_needs_a_licence_that_allows_listing() {
    if missing("wasm32-wasip2") || missing("just") {
        return;
    }
    let _one = BUILDS.lock().unwrap_or_else(|e| e.into_inner());
    let project = init("check-test", &[]);
    succeeds("just", &["check"], &project);
    edit(&project, "hedjr-plugin.json", |text| {
        text.replace("MIT OR Apache-2.0", "CC-BY-NC-4.0")
    });
    let error = fails("just", &["check"], &project);
    assert!(error.contains("OSI-approved"), "{error}");

    edit(&project, "hedjr-plugin.json", |text| {
        text.replace("CC-BY-NC-4.0", "MIT").replace("Reads it", "")
    });
    let error = fails("just", &["check"], &project);
    assert!(error.contains("'description' is required"), "{error}");
}

#[test]
fn just_package_writes_files_that_git_ignores() {
    if missing("wasm32-wasip2") || missing("just") || missing("git") {
        return;
    }
    let _one = BUILDS.lock().unwrap_or_else(|e| e.into_inner());
    let project = init("package-test", &[]);
    let output = succeeds("just", &["package"], &project);
    assert!(output.contains("just verify-release"), "{output}");
    assert!(project.join("dist/plugin.wasm").is_file());
    assert!(project.join("dist/hedjr-plugin.json").is_file());
    succeeds("git", &["init"], &project);
    succeeds("git", &["add", "--all"], &project);
    let files = succeeds("git", &["ls-files"], &project);
    assert!(
        !files.contains("dist/") && !files.contains(".wasm"),
        "{files}"
    );
    assert_eq!(files.matches("hedjr-plugin.json").count(), 1, "{files}");
}

#[test]
fn just_release_pushes_a_tag_only_for_a_checked_and_committed_project() {
    if missing("wasm32-wasip2") || missing("just") || missing("git") {
        return;
    }
    let _one = BUILDS.lock().unwrap_or_else(|e| e.into_inner());
    let project = init("release-test", &["--ci=github"]);
    let remote = workspace().join("remote.git");
    let _ = fs::remove_dir_all(&remote);
    let remote = remote.to_str().unwrap();
    succeeds("git", &["init", "--bare", remote], &workspace());
    succeeds("git", &["init"], &project);
    succeeds("git", &["remote", "add", "origin", remote], &project);
    let tags = || succeeds("git", &["ls-remote", "--tags", "origin"], &project);
    let commit = || {
        succeeds("git", &["add", "--all"], &project);
        succeeds("git", &["commit", "-m", "Change"], &project);
    };

    let error = fails("just", &["release"], &project);
    assert!(error.contains("Commit these changes first"), "{error}");

    // The first build creates Cargo.lock, which belongs in the release.
    succeeds("just", &["check"], &project);
    commit();

    edit(&project, "tests/statement.rs", |code| {
        code.replace("assert_eq!(rows.len(), 2)", "assert_eq!(rows.len(), 3)")
    });
    commit();
    fails("just", &["release"], &project);
    assert_eq!(tags(), "");
    assert_eq!(succeeds("git", &["tag"], &project), "");

    edit(&project, "tests/statement.rs", |code| {
        code.replace("assert_eq!(rows.len(), 3)", "assert_eq!(rows.len(), 2)")
    });
    commit();
    succeeds("just", &["release"], &project);
    assert!(tags().trim_end().ends_with("refs/tags/0.1.0"), "{}", tags());

    let error = fails("just", &["release"], &project);
    assert!(error.contains("already tagged"), "{error}");
}

#[test]
fn just_verify_release_expects_the_version_in_the_project() {
    if missing("wasm32-wasip2") || missing("just") {
        return;
    }
    let _one = BUILDS.lock().unwrap_or_else(|e| e.into_inner());
    let project = init("verify-test", &[]);
    let error = fails("just", &["verify-release"], &project);
    assert!(
        error.contains("Set url at the top of the justfile"),
        "{error}"
    );

    succeeds("just", &["package"], &project);
    let manifest = fs::read(project.join("dist/hedjr-plugin.json")).unwrap();
    let wasm = fs::read(project.join("dist/plugin.wasm")).unwrap();
    let server = Server::start(move |path| match path {
        "/you/plugin/releases/download/latest/hedjr-plugin.json" => Reply::ok(manifest.clone()),
        "/you/plugin/releases/download/0.1.0/plugin.wasm" => Reply::ok(wasm.clone()),
        _ => Reply::status(404),
    });
    edit(&project, "justfile", |text| {
        text.replace(
            "url := \"\"",
            &format!("url := \"{}/you/plugin\"", server.base),
        )
    });
    succeeds("just", &["verify-release"], &project);

    set_version(&project, "0.2.0");
    let error = fails("just", &["verify-release"], &project);
    assert!(
        error.contains("0.1.0") && error.contains("0.2.0"),
        "{error}"
    );
}
