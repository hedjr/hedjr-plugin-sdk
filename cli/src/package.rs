//! Turns a built plugin and its author's `hedjr-plugin.json` into the two
//! files of a release.

use {
    anyhow::{anyhow, bail, Context, Result},
    hedjr_plugin_host::{
        is_core_plugin_id, AuthorManifest, LoadedPlugin, PluginRuntime, MANIFEST_FILE, PLUGIN_FILE,
    },
    std::{
        fs, io,
        path::{Path, PathBuf},
    },
};

pub fn read_author_manifest(path: &Path) -> Result<AuthorManifest> {
    let text = fs::read_to_string(path).with_context(|| {
        format!(
            "could not read {}; run this in the plugin's own folder, or name the file with --manifest",
            path.display()
        )
    })?;
    AuthorManifest::parse(&text).with_context(|| format!("{} can't be used", path.display()))
}

pub fn refuse_core_id(id: &str) -> Result<()> {
    if is_core_plugin_id(id) {
        bail!("'{id}' is the id of a core plugin, which is built into hedjr; choose another id");
    }
    Ok(())
}

/// A build that passed the checks a server applies.
pub struct Build {
    pub plugin: LoadedPlugin,
    pub bytes: Vec<u8>,
}

/// Checks a built plugin together with its author's details.
pub fn load_build(wasm: &Path, author: &AuthorManifest) -> Result<Build> {
    let bytes = fs::read(wasm).with_context(|| format!("could not read {}", wasm.display()))?;
    let runtime = PluginRuntime::global()?;
    let code = runtime.compile(&bytes)?;
    let manifest = author.publish(code.kind, &code.sha256);
    let plugin = runtime.load(&manifest, &bytes)?;
    Ok(Build { plugin, bytes })
}

pub fn check_expected_version(expected: Option<&str>, actual: &str) -> Result<()> {
    match expected {
        Some(expected) if expected != actual => {
            bail!("expected version {expected}, but {MANIFEST_FILE} says {actual}")
        }
        _ => Ok(()),
    }
}

/// Writes both files to `out`. They are written in full beside their final
/// names first, so that a failure leaves what was there before.
pub fn write(build: &Build, out: &Path, author_file: &Path) -> Result<()> {
    if is_same_file(&out.join(MANIFEST_FILE), author_file) {
        bail!(
            "packaging into {} would replace your own {MANIFEST_FILE}; choose another folder",
            out.display()
        );
    }
    let created = first_missing(out);
    let result = write_files(build, out);
    if result.is_err() {
        if let Some(created) = created {
            let _ = fs::remove_dir_all(created);
        }
    }
    result
}

fn write_files(build: &Build, out: &Path) -> Result<()> {
    let failed = |path: &Path| format!("could not write {}", path.display());
    fs::create_dir_all(out).with_context(|| failed(out))?;
    let temporary = out.join(format!(".hedjr-plugin-{}", std::process::id()));
    fs::create_dir(&temporary).with_context(|| failed(&temporary))?;

    let manifest = build.plugin.manifest.to_json();
    let files: [(&str, &[u8]); 2] = [
        (PLUGIN_FILE, &build.bytes),
        (MANIFEST_FILE, manifest.as_bytes()),
    ];
    let result = (|| {
        for (name, contents) in files {
            let path = temporary.join(name);
            fs::write(&path, contents).with_context(|| failed(&path))?;
        }
        for (name, _) in files {
            let path = out.join(name);
            fs::rename(temporary.join(name), &path).with_context(|| failed(&path))?;
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(&temporary);
    result
}

fn is_same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// The highest folder that has to be created for `path` to exist.
fn first_missing(path: &Path) -> Option<PathBuf> {
    path.ancestors()
        .filter(|path| !path.as_os_str().is_empty())
        .take_while(|path| !path.exists())
        .last()
        .map(Path::to_path_buf)
}

/// The local plugins folder to use: the one given, the one set, or the desktop
/// app's if it has been run.
pub fn local_plugins_folder(
    given: Option<PathBuf>,
    set: Option<PathBuf>,
    desktop: Option<PathBuf>,
) -> Result<PathBuf> {
    given
        .or(set.filter(|path| !path.as_os_str().is_empty()))
        .or(desktop.filter(|path| path.is_dir()))
        .ok_or_else(|| {
            anyhow!(
                "no local plugins folder is known. Give one (hedjr-plugin dev <wasm> <folder>), \
                 or set HEDJR_LOCAL_PLUGINS_DIR to the folder your hedjr server uses. The desktop \
                 app creates its own the first time it runs"
            )
        })
}

/// `local-plugins` beside the desktop app's database, whether or not it exists.
pub fn desktop_local_plugins() -> Option<PathBuf> {
    let absolute = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let data = if cfg!(target_os = "macos") {
        absolute("HOME")?.join("Library/Application Support")
    } else {
        absolute("XDG_DATA_HOME").or_else(|| Some(absolute("HOME")?.join(".local/share")))?
    };
    Some(data.join("hedjr/local-plugins"))
}

/// Whether `folder` can become a new project.
pub fn is_empty_or_missing(folder: &Path) -> io::Result<bool> {
    match fs::read_dir(folder) {
        Ok(mut entries) => Ok(entries.next().is_none()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(e) => Err(e),
    }
}
