use super::*;

fn surroundings() -> Surroundings {
    let dir = std::env::temp_dir().join(format!(
        "hedjr-plugin-init-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("home")).unwrap();
    Surroundings {
        git_name: Some("Alex Example".to_string()),
        home: Some(dir.join("home")),
        current_dir: dir,
    }
}

fn args(list: &[&str]) -> InitArgs {
    #[derive(clap::Parser)]
    struct Wrapper {
        #[command(flatten)]
        init: InitArgs,
    }
    let list = std::iter::once("init").chain(list.iter().copied());
    <Wrapper as clap::Parser>::parse_from(list).init
}

/// Runs `init` as in a terminal, giving the plan and everything it printed.
fn answer(given: &[&str], around: &Surroundings, answers: &[&str]) -> (Result<Project>, String) {
    let input: String = answers.iter().map(|answer| format!("{answer}\n")).collect();
    let mut input = io::Cursor::new(input);
    let mut output = Vec::new();
    let project = plan(
        args(given),
        around,
        Some(&mut Asker {
            input: &mut input,
            output: &mut output,
        }),
    );
    (project, String::from_utf8(output).unwrap())
}

const ALL: [&str; 9] = [
    "my-bank",
    "--name=My Bank CSV",
    "--kind=transactions",
    "--description=Reads My Bank",
    "--author=Alex",
    "--license=MIT",
    "--url=",
    "--ci=none",
    "--dir=here",
];

/// `ALL` with one argument replaced, or left out when `with` is empty.
fn all_but(prefix: &str, with: &str) -> Vec<String> {
    let mut list: Vec<String> = ALL
        .iter()
        .filter(|argument| !argument.starts_with(prefix))
        .map(|argument| argument.to_string())
        .collect();
    if !with.is_empty() {
        list.push(with.to_string());
    }
    list
}

fn as_strs(list: &[String]) -> Vec<&str> {
    list.iter().map(String::as_str).collect()
}

fn file(project: &Project, name: &str) -> String {
    files(project)
        .into_iter()
        .find(|(path, _)| *path == name)
        .unwrap_or_else(|| panic!("there is no {name}"))
        .1
}

#[test]
fn everything_is_asked_for_without_arguments() {
    let around = surroundings();
    let (project, output) = answer(
        &[],
        &around,
        &[
            "my-bank",
            "My Bank CSV",
            "1",
            "Reads My Bank",
            "",
            "",
            "https://github.com/alex/hedjr-plugin-my-bank",
            "",
            "",
        ],
    );
    let project = project.unwrap();
    assert_eq!(project.details.id, "my-bank");
    assert_eq!(project.details.name, "My Bank CSV");
    assert_eq!(project.kind, PluginKind::Transactions);
    assert_eq!(project.details.description, "Reads My Bank");
    assert_eq!(project.details.author, "Alex Example");
    assert_eq!(project.details.license, "MIT OR Apache-2.0");
    assert_eq!(project.ci, Some(Ci::GitHub));
    assert_eq!(project.dir, around.current_dir.join("hedjr-plugin-my-bank"));
    let positions: Vec<usize> = [
        "Plugin id: ",
        "Display name: ",
        "What kind of plugin is this?",
        "Description: ",
        "Author [Alex Example]: ",
        "Licence [MIT OR Apache-2.0]: ",
        "Project URL (optional): ",
        "[github]: ",
        "Folder [./hedjr-plugin-my-bank]: ",
    ]
    .iter()
    .map(|question| {
        output
            .find(question)
            .unwrap_or_else(|| panic!("{question}: {output}"))
    })
    .collect();
    assert!(positions.is_sorted(), "{output}");
}

#[test]
fn only_what_is_not_given_is_asked_for() {
    let around = surroundings();
    let (project, output) = answer(
        &["my-bank", "--kind", "trades"],
        &around,
        &["My Bank", "Reads it", "", "", "", "", ""],
    );
    assert_eq!(project.unwrap().kind, PluginKind::Trades);
    assert!(!output.contains("Plugin id"), "{output}");
    assert!(!output.contains("What kind"), "{output}");

    // Everything is given, so there is no question and no input is needed.
    let (project, output) = answer(&ALL, &around, &[]);
    let project = project.unwrap();
    assert_eq!((project.url, project.ci), (None, None));
    assert_eq!(output, "");
}

#[test]
fn a_notification_plugin_starts_with_settings_that_work() {
    let around = surroundings();
    let list = all_but("--kind", "");
    let (project, output) = answer(&as_strs(&list), &around, &["3"]);
    let project = project.unwrap();
    assert_eq!(project.kind, PluginKind::Notifications);
    assert!(output.contains("3) Notifications"), "{output}");

    let manifest = AuthorManifest::parse(&file(&project, MANIFEST_FILE)).unwrap();
    assert_eq!(manifest.settings, example_settings(project.kind));
    let readme = file(&project, "README.md");
    assert!(readme.contains("**Settings → Notifications**"), "{readme}");
    assert!(
        readme.contains("tests/message.rs") && !readme.contains("import"),
        "{readme}"
    );
    assert!(next_steps(&project, true).contains("Settings → Notifications"));

    // Other kinds have none.
    let importer = plan(args(&ALL), &around, None).unwrap();
    assert!(!file(&importer, MANIFEST_FILE).contains("settings"));
}

#[test]
fn a_price_plugin_starts_with_settings_that_work() {
    let around = surroundings();
    let list = all_but("--kind", "");
    let (project, output) = answer(&as_strs(&list), &around, &["4"]);
    let project = project.unwrap();
    assert_eq!(project.kind, PluginKind::Prices);
    assert!(output.contains("4) Investment prices"), "{output}");

    let manifest = AuthorManifest::parse(&file(&project, MANIFEST_FILE)).unwrap();
    assert_eq!(manifest.settings, example_settings(project.kind));
    let readme = file(&project, "README.md");
    assert!(
        readme.contains("**Settings → Investment prices**"),
        "{readme}"
    );
    assert!(
        readme.contains("tests/prices.rs") && !readme.contains("import"),
        "{readme}"
    );
    assert!(next_steps(&project, true).contains("Settings → Investment prices"));
}

#[test]
fn an_invalid_answer_is_asked_for_again() {
    let around = surroundings();
    let list = all_but("my-bank", "");
    let (project, output) = answer(
        &as_strs(&list),
        &around,
        &["My Bank", "install", "ofx", "my-bank"],
    );
    assert_eq!(project.unwrap().details.id, "my-bank");
    assert_eq!(output.matches("Plugin id: ").count(), 4, "{output}");
    assert!(
        output.contains("reserved") && output.contains("core plugin"),
        "{output}"
    );

    let list = all_but("--description", "");
    let (project, output) = answer(&as_strs(&list), &around, &["  ", "Reads it"]);
    assert_eq!(project.unwrap().details.description, "Reads it");
    assert!(output.contains("the description is required"), "{output}");

    // There is no suggestion for the kind, so an empty answer isn't one.
    let list = all_but("--kind", "");
    let (project, output) = answer(&as_strs(&list), &around, &["", "5", "2"]);
    assert_eq!(project.unwrap().kind, PluginKind::Trades);
    assert_eq!(output.matches("> ").count(), 3, "{output}");
}

#[test]
fn an_invalid_argument_fails_before_any_question() {
    let around = surroundings();
    for (prefix, with) in [
        ("my-bank", "ofx"),
        ("my-bank", "My_Bank"),
        ("--name", "--name= "),
        ("--name", "--name=two\nlines"),
        ("--kind", "--kind=loans"),
        ("--url", "--url=you/plugin"),
        ("--ci", "--ci=jenkins"),
    ] {
        let list = all_but(prefix, with);
        let (project, output) = answer(&as_strs(&list), &around, &["x"; 9]);
        assert!(project.is_err(), "{with}");
        assert_eq!(output, "", "{with}");
        assert!(
            plan(args(&as_strs(&list)), &around, None).is_err(),
            "{with}"
        );
    }
}

#[test]
fn the_end_of_the_input_cancels() {
    let (project, _) = answer(&[], &surroundings(), &["my-bank"]);
    assert!(project.unwrap_err().to_string().contains("cancelled"));
}

#[test]
fn the_workflow_suggested_depends_on_the_host() {
    let around = surroundings();
    for (url, expected) in [
        ("https://github.com/a/b", Some(Ci::GitHub)),
        ("https://gitlab.com/a/b", Some(Ci::GitLab)),
        ("https://codeberg.org/a/b", Some(Ci::Forgejo)),
        ("https://gitea.com/a/b", None),
        ("https://git.example.org/a/b", None),
        ("", None),
    ] {
        let list: Vec<String> = all_but("--url", "")
            .into_iter()
            .filter(|argument| !argument.starts_with("--ci"))
            .collect();
        let (project, _) = answer(&as_strs(&list), &around, &[url, ""]);
        assert_eq!(project.unwrap().ci, expected, "{url}");
    }
}

#[test]
fn a_script_is_told_every_missing_argument() {
    let around = surroundings();
    let error = plan(args(&["my-bank", "--name", "My Bank CSV"]), &around, None)
        .unwrap_err()
        .to_string();
    for argument in ["--kind", "--description", "--author"] {
        assert!(error.contains(argument), "{error}");
    }
    assert!(
        !error.contains("--name") && !error.contains("<id>"),
        "{error}"
    );
}

#[test]
fn a_script_gets_defaults_for_the_rest() {
    let around = surroundings();
    let project = plan(args(&ALL[..5]), &around, None).unwrap();
    assert_eq!(project.details.license, "MIT OR Apache-2.0");
    assert_eq!((&project.url, project.ci), (&None, None));
    assert_eq!(project.dir, around.current_dir.join("hedjr-plugin-my-bank"));
}

#[test]
fn without_a_git_name_no_author_is_suggested() {
    let around = Surroundings {
        git_name: None,
        ..surroundings()
    };
    let list = all_but("--author", "");
    let (project, output) = answer(&as_strs(&list), &around, &["", "Sam"]);
    assert_eq!(project.unwrap().details.author, "Sam");
    assert!(output.contains("Author: "), "{output}");
}

#[test]
fn a_folder_can_start_with_a_tilde_and_need_parents() {
    let around = surroundings();
    let list = all_but("--dir", "");
    let (project, _) = answer(&as_strs(&list), &around, &["~/plugins/bank"]);
    let project = project.unwrap();
    let expected = around.current_dir.join("home/plugins/bank");
    assert_eq!(project.dir, expected);
    create(&project).unwrap();
    assert!(expected.join(MANIFEST_FILE).is_file());
}

#[test]
fn a_folder_with_files_in_it_is_refused() {
    let around = surroundings();
    let full = around.current_dir.join("full");
    fs::create_dir(&full).unwrap();
    fs::write(full.join("notes.txt"), "mine").unwrap();

    let list = all_but("--dir", "");
    let (project, output) = answer(&as_strs(&list), &around, &["full", "empty"]);
    assert_eq!(project.unwrap().dir, around.current_dir.join("empty"));
    assert!(output.contains("already has files in it"), "{output}");

    let list = all_but("--dir", "--dir=full");
    let error = plan(args(&as_strs(&list)), &around, None)
        .unwrap_err()
        .to_string();
    assert!(error.contains("already has files in it"), "{error}");
    assert_eq!(fs::read_dir(&full).unwrap().count(), 1);
}

#[test]
fn each_licence_comes_with_its_text() {
    let around = surroundings();
    for (licence, expected) in [
        ("MIT OR Apache-2.0", vec!["LICENSE-APACHE", "LICENSE-MIT"]),
        ("MIT", vec!["LICENSE"]),
        ("Apache-2.0", vec!["LICENSE"]),
        ("GPL-3.0-or-later", vec![]),
        ("Proprietary", vec![]),
    ] {
        let list = all_but("--license", &format!("--license={licence}"));
        let project = plan(args(&as_strs(&list)), &around, None).unwrap();
        let mut texts: Vec<&str> = files(&project)
            .into_iter()
            .map(|(name, _)| name)
            .filter(|name| name.starts_with("LICENSE"))
            .collect();
        texts.sort();
        assert_eq!(texts, expected, "{licence}");
        let steps = next_steps(&project, true);
        assert_eq!(
            steps.contains("Add the text of your licence"),
            expected.is_empty(),
            "{steps}"
        );
    }
    let project = plan(args(&ALL), &around, None).unwrap();
    assert!(file(&project, "LICENSE").contains(" Alex\n"));
}

#[test]
fn a_missing_wasm_target_is_mentioned() {
    let project = plan(args(&ALL), &surroundings(), None).unwrap();
    assert!(next_steps(&project, false).contains("rustup target add wasm32-wasip2"));
    assert!(!next_steps(&project, true).contains("rustup target add"));
}

#[test]
fn quotes_and_markup_in_the_details_stay_text() {
    let around = surroundings();
    let name = r#"The "Best" <b>Bank</b> \ @@url@@ *CSV*"#;
    let list = all_but("--name", &format!("--name={name}"));
    let project = plan(args(&as_strs(&list)), &around, None).unwrap();
    let manifest = AuthorManifest::parse(&file(&project, MANIFEST_FILE)).unwrap();
    assert_eq!(manifest.name, name);
    let readme = file(&project, "README.md");
    assert!(
        readme.starts_with(r#"# The "Best" \<b\>Bank\</b\> \\ \@\@url\@\@ \*CSV\*"#),
        "{readme}"
    );
}

#[test]
fn the_sdk_asked_for_is_this_one() {
    let sdk = include_str!("../../../sdk/Cargo.toml");
    let version = sdk
        .lines()
        .find_map(|line| line.strip_prefix("version = \""))
        .unwrap();
    let minor: Vec<&str> = version.trim_end_matches('"').split('.').take(2).collect();
    let project = plan(args(&ALL), &surroundings(), None).unwrap();
    let expected = format!("hedjr-plugin-sdk = \"{}\"", minor.join("."));
    assert!(
        file(&project, "Cargo.toml").contains(&expected),
        "{expected}"
    );
}

#[test]
fn the_suggested_licence_can_be_listed() {
    check_listable(SUGGESTED_LICENCE).unwrap();
}

fn with_ci(ci: &str) -> Project {
    let list = all_but("--ci", &format!("--ci={ci}"));
    plan(args(&as_strs(&list)), &surroundings(), None).unwrap()
}

#[test]
fn every_just_command_in_the_readme_exists() {
    for ci in ["none", "forgejo", "github", "gitlab"] {
        let project = with_ci(ci);
        let recipes: Vec<String> = file(&project, "justfile")
            .lines()
            .filter(|line| line.starts_with(|c: char| c.is_ascii_lowercase()))
            .filter(|line| !line.contains(":=") && !line.starts_with("set "))
            .filter_map(|line| line.split([' ', ':']).next().map(str::to_string))
            .collect();
        let readme = file(&project, "README.md");
        let mut named: Vec<&str> = readme
            .split("`just ")
            .skip(1)
            .filter_map(|rest| rest.split(['`', ' ']).next())
            .collect();
        named.retain(|name| *name != "commands");
        assert!(named.len() >= 6, "{named:?}");
        for name in &named {
            assert!(
                recipes.iter().any(|recipe| recipe == name),
                "{ci}: just {name}"
            );
        }
        let publish = if ci == "none" { "package" } else { "release" };
        let order: Vec<&str> = recipes
            .iter()
            .map(String::as_str)
            .filter(|recipe| *recipe != "default")
            .collect();
        assert_eq!(
            order,
            ["setup", "test", "dev", "check", publish, "verify-release"]
        );
        assert!(named.contains(&publish), "{ci}");
    }
}

#[test]
fn a_gitlab_projects_readme_says_what_has_to_be_public() {
    assert!(file(&with_ci("gitlab"), "README.md").contains("package\n   registry must be public"));
}

/// The parts of a workflow in the order they have to run.
#[test]
fn workflows_check_everything_before_they_publish() {
    for (ci, path, publish) in [
        (
            "github",
            ".github/workflows/release.yml",
            "gh release create",
        ),
        (
            "forgejo",
            ".forgejo/workflows/release.yml",
            "api POST /releases",
        ),
        ("gitlab", ".gitlab-ci.yml", "\"$PROJECT/releases\""),
    ] {
        let workflow = file(&with_ci(ci), path);
        let mut position = 0;
        for step in [
            "is already published",
            "cargo test",
            "sha256sum --check",
            "hedjr-plugin validate",
            "--expect-version \"$VERSION\"",
            publish,
            "hedjr-plugin check-url",
        ] {
            let found = workflow[position..]
                .find(step)
                .unwrap_or_else(|| panic!("{ci}: '{step}' is missing or too early"));
            position += found;
        }
        let version = format!("HEDJR_PLUGIN_VERSION: \"{}\"", env!("CARGO_PKG_VERSION"));
        assert!(workflow.contains(&version), "{ci}");
    }

    let github = file(&with_ci("github"), ".github/workflows/release.yml");
    let created = github.find("--draft --title").unwrap();
    assert!(github[created..].contains("--draft=false"));

    let forgejo = file(&with_ci("forgejo"), ".forgejo/workflows/release.yml");
    let created = forgejo.find("draft: true").unwrap();
    let uploaded = created + forgejo[created..].find("/assets?name=").unwrap();
    assert!(forgejo[uploaded..].contains(r#"{"draft": false}"#));

    let gitlab = file(&with_ci("gitlab"), ".gitlab-ci.yml");
    let uploaded = gitlab.find("--upload-file").unwrap();
    assert!(gitlab[uploaded..].contains("--request POST"));
}

#[test]
fn workflows_are_valid_yaml() {
    for (ci, path) in [
        ("github", ".github/workflows/release.yml"),
        ("forgejo", ".forgejo/workflows/release.yml"),
        ("gitlab", ".gitlab-ci.yml"),
    ] {
        let workflow = file(&with_ci(ci), path);
        let yaml: serde_yaml::Value =
            serde_yaml::from_str(&workflow).unwrap_or_else(|e| panic!("{ci}: {e}"));
        let release = match ci {
            "gitlab" => &yaml["release"]["script"][0],
            _ => &yaml["jobs"]["release"]["steps"][0]["run"],
        };
        assert!(release.is_string(), "{ci}");
    }
}
