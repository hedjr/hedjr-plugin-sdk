//! Creates a plugin project from the templates in `cli/templates/`.

use {
    crate::{
        licence::check_listable,
        package::{is_empty_or_missing, refuse_core_id},
    },
    anyhow::{anyhow, bail, Context, Result},
    hedjr_plugin_host::{
        manifest::validate_version, url::Platform, validate_plugin_id, AuthorManifest, PluginKind,
        PluginUrl, Setting, MANIFEST_FILE,
    },
    std::{
        fs,
        io::{self, BufRead, IsTerminal, Write},
        path::{Path, PathBuf},
        process::Command,
        time::{SystemTime, UNIX_EPOCH},
    },
};

macro_rules! template {
    ($path:literal) => {
        include_str!(concat!("../templates/", $path))
    };
}

const SUGGESTED_LICENCE: &str = "MIT OR Apache-2.0";
const FIRST_VERSION: &str = "0.1.0";

#[derive(clap::Args, Debug, Default, Clone)]
pub struct InitArgs {
    /// The plugin's id: lower-case letters, digits and hyphens. It can never
    /// change.
    id: Option<String>,
    /// The name users see.
    #[arg(long)]
    name: Option<String>,
    /// What the plugin is for: transactions, trades, notifications or prices.
    #[arg(long)]
    kind: Option<String>,
    /// One line on what the plugin does.
    #[arg(long)]
    description: Option<String>,
    #[arg(long)]
    author: Option<String>,
    /// An SPDX licence expression [default: MIT OR Apache-2.0].
    #[arg(long)]
    license: Option<String>,
    /// The project's public address. Leave it empty if there isn't one yet.
    #[arg(long)]
    url: Option<String>,
    /// The release workflow to add: forgejo, github, gitlab or none.
    #[arg(long)]
    ci: Option<String>,
    /// The project's own folder [default: hedjr-plugin-<id>].
    #[arg(long)]
    dir: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ci {
    Forgejo,
    GitHub,
    GitLab,
}

impl Ci {
    fn as_str(ci: Option<Ci>) -> &'static str {
        match ci {
            Some(Ci::Forgejo) => "forgejo",
            Some(Ci::GitHub) => "github",
            Some(Ci::GitLab) => "gitlab",
            None => "none",
        }
    }

    /// The workflow for a project's host. gitea.com gets none, because the
    /// Forgejo workflow isn't tested there.
    fn suggested(url: Option<&PluginUrl>) -> Option<Ci> {
        match Platform::of_known_host(url?)? {
            Platform::GitHub => Some(Ci::GitHub),
            Platform::GitLab => Some(Ci::GitLab),
            Platform::Forgejo => Some(Ci::Forgejo),
            Platform::Gitea => None,
        }
    }
}

/// Everything needed to create a project, already checked.
#[derive(Debug, Clone)]
struct Project {
    details: AuthorManifest,
    kind: PluginKind,
    url: Option<PluginUrl>,
    ci: Option<Ci>,
    dir: PathBuf,
}

/// What the answers depend on besides the author.
struct Surroundings {
    git_name: Option<String>,
    current_dir: PathBuf,
    home: Option<PathBuf>,
}

impl Surroundings {
    fn read() -> Result<Self> {
        let git_name = Command::new("git")
            .args(["config", "--get", "user.name"])
            .output()
            .ok()
            .filter(|output| output.status.success())
            .and_then(|output| String::from_utf8(output.stdout).ok())
            .and_then(|name| parse_text("author", &name).ok());
        Ok(Surroundings {
            git_name,
            current_dir: std::env::current_dir().context("could not find the current folder")?,
            home: std::env::var_os("HOME").map(PathBuf::from),
        })
    }

    /// The shell only expands `~` in some places, and never in an answer.
    fn parse_dir(&self, text: &str) -> Result<PathBuf> {
        let text = text.trim();
        if text.is_empty() {
            bail!("a folder is required");
        }
        let path = match (text.strip_prefix('~'), &self.home) {
            (Some(""), Some(home)) => home.clone(),
            (Some(rest), Some(home)) if rest.starts_with('/') => {
                home.join(rest.trim_start_matches('/'))
            }
            _ => PathBuf::from(text),
        };
        // Leaves out the "./" of the suggestion.
        let path: PathBuf = self.current_dir.join(path).components().collect();
        match is_empty_or_missing(&path) {
            Ok(true) => Ok(path),
            Ok(false) => bail!(
                "{} already has files in it; choose another folder",
                path.display()
            ),
            Err(e) => bail!("{} can't be used: {e}", path.display()),
        }
    }
}

fn parse_id(text: &str) -> Result<String> {
    let id = text.trim();
    validate_plugin_id(id)?;
    refuse_core_id(id)?;
    Ok(id.to_string())
}

fn parse_text(what: &str, text: &str) -> Result<String> {
    let text = text.trim();
    if text.is_empty() {
        bail!("the {what} is required");
    }
    if text.contains(char::is_control) {
        bail!("the {what} has to be a single line of plain text");
    }
    Ok(text.to_string())
}

fn parse_kind(text: &str) -> Result<PluginKind> {
    match text.trim().to_ascii_lowercase().as_str() {
        "1" | "transactions" => Ok(PluginKind::Transactions),
        "2" | "trades" => Ok(PluginKind::Trades),
        "3" | "notifications" => Ok(PluginKind::Notifications),
        "4" | "prices" => Ok(PluginKind::Prices),
        _ => bail!(
            "'{text}' is not a kind of plugin; choose 1 (transactions), 2 (trades), \
             3 (notifications) or 4 (prices)"
        ),
    }
}

/// The settings the template of this kind uses. The author replaces them with
/// what their service or source needs.
fn example_settings(kind: PluginKind) -> Vec<Setting> {
    let settings = match kind {
        PluginKind::Notifications => template!("notifications/settings.json"),
        PluginKind::Prices => template!("prices/settings.json"),
        PluginKind::Transactions | PluginKind::Trades => return Vec::new(),
    };
    serde_json::from_str(settings).expect("the example settings are valid")
}

fn parse_url(text: &str) -> Result<Option<PluginUrl>> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    Ok(Some(text.parse()?))
}

fn parse_ci(text: &str) -> Result<Option<Ci>> {
    match text.trim().to_ascii_lowercase().as_str() {
        "forgejo" => Ok(Some(Ci::Forgejo)),
        "github" => Ok(Some(Ci::GitHub)),
        "gitlab" => Ok(Some(Ci::GitLab)),
        "none" => Ok(None),
        _ => bail!("'{text}' is not a release workflow; choose forgejo, github, gitlab or none"),
    }
}

/// Asks questions on a terminal, or whatever stands in for one in a test.
struct Asker<'a> {
    input: &'a mut dyn BufRead,
    output: &'a mut dyn Write,
}

impl Asker<'_> {
    /// Repeats the question until `parse` accepts the answer.
    fn ask<T>(
        &mut self,
        question: &str,
        suggestion: Option<&str>,
        parse: impl Fn(&str) -> Result<T>,
    ) -> Result<T> {
        loop {
            match suggestion {
                Some(suggestion) => write!(self.output, "{question} [{suggestion}]: ")?,
                None if question.ends_with('>') => write!(self.output, "{question} ")?,
                None => write!(self.output, "{question}: ")?,
            }
            self.output.flush()?;

            let mut answer = String::new();
            if self.input.read_line(&mut answer)? == 0 {
                bail!("cancelled; nothing was created");
            }
            let answer = match (answer.trim(), suggestion) {
                ("", Some(suggestion)) => suggestion,
                (answer, _) => answer,
            };
            match parse(answer) {
                Ok(value) => return Ok(value),
                Err(e) => writeln!(self.output, "  {e}")?,
            }
        }
    }
}

/// Works out the project from the arguments and, when there is someone to
/// ask, their answers. Arguments are checked before the first question.
fn plan(args: InitArgs, around: &Surroundings, asker: Option<&mut Asker>) -> Result<Project> {
    let given = |argument: &str, e: anyhow::Error| anyhow!("{argument}: {e}");
    let id = args.id.as_deref().map(parse_id).transpose();
    let id = id.map_err(|e| given("the plugin's id", e))?;
    let text = |argument: &str, what: &str, value: &Option<String>| {
        value
            .as_deref()
            .map(|value| parse_text(what, value))
            .transpose()
            .map_err(|e| given(argument, e))
    };
    let name = text("--name", "display name", &args.name)?;
    let description = text("--description", "description", &args.description)?;
    let author = text("--author", "author", &args.author)?;
    let license = text("--license", "licence", &args.license)?;
    let kind = args.kind.as_deref().map(parse_kind).transpose();
    let kind = kind.map_err(|e| given("--kind", e))?;
    let url = args.url.as_deref().map(parse_url).transpose();
    let url = url.map_err(|e| given("--url", e))?;
    let ci = args.ci.as_deref().map(parse_ci).transpose();
    let ci = ci.map_err(|e| given("--ci", e))?;
    let dir = args.dir.as_deref().map(|dir| around.parse_dir(dir));
    let dir = dir.transpose().map_err(|e| given("--dir", e))?;

    let folder_name = |id: &str| format!("hedjr-plugin-{id}");

    let project = match asker {
        Some(asker) => {
            let id = match id {
                Some(id) => id,
                None => asker.ask("Plugin id", None, parse_id)?,
            };
            let name = match name {
                Some(name) => name,
                None => asker.ask("Display name", None, |a| parse_text("display name", a))?,
            };
            let kind = match kind {
                Some(kind) => kind,
                None => {
                    writeln!(asker.output, "What kind of plugin is this?")?;
                    writeln!(asker.output, "  1) Bank transaction importer")?;
                    writeln!(asker.output, "  2) Investment trade importer")?;
                    writeln!(asker.output, "  3) Notifications")?;
                    writeln!(asker.output, "  4) Investment prices")?;
                    asker.ask(">", None, parse_kind)?
                }
            };
            let description = match description {
                Some(description) => description,
                None => asker.ask("Description", None, |a| parse_text("description", a))?,
            };
            let author = match author {
                Some(author) => author,
                None => asker.ask("Author", around.git_name.as_deref(), |a| {
                    parse_text("author", a)
                })?,
            };
            let license = match license {
                Some(license) => license,
                None => asker.ask("Licence", Some(SUGGESTED_LICENCE), |a| {
                    parse_text("licence", a)
                })?,
            };
            let url = match url {
                Some(url) => url,
                None => asker.ask("Project URL (optional)", None, parse_url)?,
            };
            let ci = match ci {
                Some(ci) => ci,
                None => asker.ask(
                    "Release workflow (forgejo, github, gitlab, none)",
                    Some(Ci::as_str(Ci::suggested(url.as_ref()))),
                    parse_ci,
                )?,
            };
            let dir = match dir {
                Some(dir) => dir,
                None => {
                    let suggestion = format!("./{}", folder_name(&id));
                    asker.ask("Folder", Some(&suggestion), |a| around.parse_dir(a))?
                }
            };
            (id, name, kind, description, author, license, url, ci, dir)
        }
        None => {
            let missing: Vec<&str> = [
                ("<id>", id.is_none()),
                ("--name", name.is_none()),
                ("--kind", kind.is_none()),
                ("--description", description.is_none()),
                ("--author", author.is_none()),
            ]
            .into_iter()
            .filter_map(|(argument, missing)| missing.then_some(argument))
            .collect();
            let (Some(id), Some(name), Some(kind), Some(description), Some(author)) =
                (id, name, kind, description, author)
            else {
                bail!(
                    "missing arguments: {}. Run this in a terminal to be asked for them",
                    missing.join(", ")
                );
            };
            let dir = match dir {
                Some(dir) => dir,
                None => around.parse_dir(&folder_name(&id))?,
            };
            (
                id,
                name,
                kind,
                description,
                author,
                license.unwrap_or_else(|| SUGGESTED_LICENCE.to_string()),
                url.flatten(),
                ci.flatten(),
                dir,
            )
        }
    };

    let (id, name, kind, description, author, license, url, ci, dir) = project;
    let details = AuthorManifest {
        id,
        name,
        version: FIRST_VERSION.to_string(),
        description,
        author,
        license,
        settings: example_settings(kind),
    };
    validate_version(&details.version)?;
    details.validate()?;
    Ok(Project {
        details,
        kind,
        url,
        ci,
        dir,
    })
}

/// Escapes text for Markdown, so a name can't become markup.
fn markdown(text: &str) -> String {
    let mut escaped = String::new();
    for c in text.chars() {
        if c.is_ascii_punctuation()
            && !matches!(c, '-' | ',' | '.' | '(' | ')' | '\'' | '"' | '/' | ':')
        {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

/// Replaces every `@@name@@`. Values are inserted in one pass, so text that
/// looks like a placeholder isn't replaced again.
fn fill(template: &str, values: &[(&str, &str)]) -> String {
    let mut result = String::new();
    let mut rest = template;
    while let Some(start) = rest.find("@@") {
        let after = &rest[start + 2..];
        let end = after
            .find("@@")
            .expect("a template has an unfinished placeholder");
        let name = &after[..end];
        let (_, value) = values
            .iter()
            .find(|(key, _)| *key == name)
            .unwrap_or_else(|| panic!("a template uses the unknown placeholder '{name}'"));
        result.push_str(&rest[..start]);
        result.push_str(value);
        rest = &after[end + 2..];
    }
    result.push_str(rest);
    result
}

/// The licence texts the project can include itself, by file name.
fn licence_files(details: &AuthorManifest) -> Vec<(&'static str, String)> {
    let mit = || {
        // Exact to within a day at the turn of the year.
        let seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        let year = (1970 + seconds / 31_556_952).to_string();
        fill(
            template!("LICENSE-MIT"),
            &[("year", &year), ("author", &details.author)],
        )
    };
    let apache = || template!("LICENSE-APACHE").to_string();
    match details.license.as_str() {
        SUGGESTED_LICENCE => vec![("LICENSE-MIT", mit()), ("LICENSE-APACHE", apache())],
        "MIT" => vec![("LICENSE", mit())],
        "Apache-2.0" => vec![("LICENSE", apache())],
        _ => Vec::new(),
    }
}

/// The project's files, by path.
fn files(project: &Project) -> Vec<(&'static str, String)> {
    let Project {
        details,
        kind,
        url,
        ci,
        ..
    } = project;
    let id = details.id.as_str();
    let crate_name = format!("hedjr_plugin_{}", id.replace('-', "_"));
    let wasm = format!("target/wasm32-wasip2/release/{crate_name}.wasm");
    let url = url.as_ref().map(PluginUrl::to_string).unwrap_or_default();
    let name = markdown(&details.name);
    let description = markdown(&details.description);
    let licence = markdown(&details.license);
    let cli_version = env!("CARGO_PKG_VERSION");

    let (publish_recipe, publish_steps) = match ci {
        Some(_) => (template!("release.just"), template!("README-release.md")),
        None => (template!("package.just"), template!("README-package.md")),
    };
    let host_note = match ci {
        Some(Ci::GitHub) => template!("README-github.md"),
        Some(Ci::Forgejo) => template!("README-forgejo.md"),
        Some(Ci::GitLab) => template!("README-gitlab.md"),
        None => "",
    };
    // How the project's README describes this kind.
    let (use_it, part, test_name) = match kind {
        PluginKind::Transactions => (
            "After that you can choose it in the import dialog of a bank account.",
            "importer",
            "statement",
        ),
        PluginKind::Trades => (
            "After that you can choose it with the Import button of an investment account.",
            "importer",
            "statement",
        ),
        PluginKind::Notifications => (
            "Then turn it on and fill in its settings under **Settings → Notifications**.",
            "notifier",
            "message",
        ),
        PluginKind::Prices => (
            "Then turn it on and fill in its settings under **Settings → Investment prices**.",
            "price source",
            "prices",
        ),
    };
    // Where to go in hedjr after `just dev`.
    let try_it = match kind {
        PluginKind::Notifications => template!("README-try-notifications.md"),
        PluginKind::Prices => template!("README-try-prices.md"),
        PluginKind::Transactions | PluginKind::Trades => "",
    };

    let values = [
        ("id", id),
        ("crate", crate_name.as_str()),
        ("wasm", wasm.as_str()),
        ("url", url.as_str()),
        ("name", name.as_str()),
        ("description", description.as_str()),
        ("licence", licence.as_str()),
        ("cli_version", cli_version),
        ("use_it", use_it),
        ("part", part),
        ("test_name", test_name),
        ("try_it", try_it.trim_end()),
        ("host_note", host_note.trim_end()),
    ];
    let publish_recipe = fill(publish_recipe, &values);
    let publish_steps = fill(publish_steps, &values);
    let mut with_parts = values.to_vec();
    with_parts.push(("publish_recipe", publish_recipe.trim_end()));
    with_parts.push(("publish_steps", publish_steps.trim_end()));

    let manifest = serde_json::to_string_pretty(details).expect("the details are valid JSON");
    let (code, test) = match kind {
        PluginKind::Transactions => (
            template!("transactions/lib.rs"),
            template!("transactions/statement.rs"),
        ),
        PluginKind::Trades => (template!("trades/lib.rs"), template!("trades/statement.rs")),
        PluginKind::Notifications => (
            template!("notifications/lib.rs"),
            template!("notifications/message.rs"),
        ),
        PluginKind::Prices => (template!("prices/lib.rs"), template!("prices/prices.rs")),
    };

    let mut files = vec![
        (MANIFEST_FILE, format!("{manifest}\n")),
        (
            "Cargo.toml",
            fill(template!("Cargo.toml.template"), &values),
        ),
        ("src/lib.rs", code.to_string()),
        (
            match kind {
                PluginKind::Notifications => "tests/message.rs",
                PluginKind::Prices => "tests/prices.rs",
                PluginKind::Transactions | PluginKind::Trades => "tests/statement.rs",
            },
            fill(test, &values),
        ),
        ("justfile", fill(template!("justfile"), &with_parts)),
        (".gitignore", template!("gitignore").to_string()),
        ("README.md", fill(template!("README.md"), &with_parts)),
    ];
    files.extend(licence_files(details));
    match ci {
        Some(Ci::GitHub) => files.push((
            ".github/workflows/release.yml",
            fill(template!("github.yml"), &values),
        )),
        Some(Ci::Forgejo) => files.push((
            ".forgejo/workflows/release.yml",
            fill(template!("forgejo.yml"), &values),
        )),
        Some(Ci::GitLab) => files.push((".gitlab-ci.yml", fill(template!("gitlab.yml"), &values))),
        None => {}
    }
    files
}

fn create(project: &Project) -> Result<()> {
    for (name, contents) in files(project) {
        let path = project.dir.join(name);
        let failed = || format!("could not write {}", path.display());
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).with_context(failed)?;
        }
        fs::write(&path, contents).with_context(failed)?;
    }
    Ok(())
}

/// Whether this computer can build plugins. Asks rustc rather than rustup,
/// which not everyone uses.
fn has_wasm_target() -> bool {
    Command::new("rustc")
        .args(["--print", "sysroot"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .is_some_and(|sysroot| {
            Path::new(sysroot.trim())
                .join("lib/rustlib/wasm32-wasip2")
                .is_dir()
        })
}

fn next_steps(project: &Project, has_wasm_target: bool) -> String {
    let mut steps = vec![format!("cd {}", project.dir.display())];
    if !has_wasm_target {
        steps.push(
            "Install the WebAssembly target: just setup (or rustup target add wasm32-wasip2)"
                .to_string(),
        );
    }
    if licence_files(&project.details).is_empty() {
        steps.push(format!(
            "Add the text of your licence ({}) in a file called LICENSE",
            project.details.license
        ));
    }
    match project.kind {
        PluginKind::Notifications => {
            steps.push(
                "Put the settings your service needs in hedjr-plugin.json, write your notifier in \
                 src/lib.rs, and test it with: just test"
                    .to_string(),
            );
            steps.push(
                "Try it in hedjr: just dev, then turn it on under Settings → Notifications"
                    .to_string(),
            );
        }
        PluginKind::Prices => {
            steps.push(
                "Put the settings your source needs in hedjr-plugin.json, write your price source \
                 in src/lib.rs, and test it with: just test"
                    .to_string(),
            );
            steps.push(
                "Try it in hedjr: just dev, then turn it on under Settings → Investment prices"
                    .to_string(),
            );
        }
        PluginKind::Transactions | PluginKind::Trades => {
            steps
                .push("Write your importer in src/lib.rs, and test it with: just test".to_string());
            steps.push("Try it in hedjr: just dev".to_string());
        }
    }
    steps.push(match project.ci {
        Some(_) => "Publish it: just check, then just release".to_string(),
        None => "Publish it: just check, then just package".to_string(),
    });

    let mut text = String::from("Next steps:\n");
    for (i, step) in steps.iter().enumerate() {
        text.push_str(&format!("  {}. {step}\n", i + 1));
    }
    text.push_str(
        "README.md explains each step, and gives the plain commands if you don't use just.\n",
    );
    text
}

pub fn run(args: InitArgs) -> Result<()> {
    let around = Surroundings::read()?;
    let project = if io::stdin().is_terminal() && io::stdout().is_terminal() {
        let mut input = io::stdin().lock();
        let mut output = io::stdout();
        plan(
            args,
            &around,
            Some(&mut Asker {
                input: &mut input,
                output: &mut output,
            }),
        )?
    } else {
        plan(args, &around, None)?
    };
    create(&project)?;

    println!(
        "\nCreated {} in {}\n",
        project.details.name,
        project.dir.display()
    );
    if check_listable(&project.details.license).is_err() {
        println!(
            "Warning: with the licence '{}' this plugin can't be in the community index. \
             It can only be run as a local plugin.\n",
            project.details.license
        );
    }
    print!("{}", next_steps(&project, has_wasm_target()));
    Ok(())
}

#[cfg(test)]
mod tests;
