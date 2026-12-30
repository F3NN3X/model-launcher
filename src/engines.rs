//! The engines the app installs and updates by itself. Every version has a
//! folder of its own, so an update never touches a running server and the one
//! before stays to go back to.

use std::{
    fs,
    io::Read as _,
    os::windows::process::CommandExt as _,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context as _, Result, bail, ensure};
use serde::Deserialize;
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

use crate::{
    engine::Engine,
    files, hub, strata,
    transfer::{self, Control, End, UNFINISHED, Wanted},
};

/// Written last, so that a folder without it is not a whole engine.
const READY: &str = ".ready";

/// A release that suits this PC.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub engine: Engine,
    pub version: String,
    /// "2026-12-19"
    pub date: String,
    pub notes: String,
    pub archive: Wanted,
    /// A second one to unpack into the same folder.
    pub more: Option<Wanted>,
}

/// A release on GitHub.
#[derive(Deserialize)]
pub struct Answer {
    pub tag_name: String,
    published_at: String,
    pub html_url: String,
    pub assets: Vec<Asset>,
}

#[derive(Clone, Deserialize)]
pub struct Asset {
    pub name: String,
    size: u64,
    /// "sha256:…"
    digest: Option<String>,
    browser_download_url: String,
}

impl Asset {
    pub fn wanted(self) -> Result<Wanted> {
        let sha256 = self
            .digest
            .as_deref()
            .and_then(|d| d.strip_prefix("sha256:"));
        let sha256 = sha256.with_context(|| format!("{} has no checksum", self.name))?;
        Ok(Wanted {
            repo: "github.com".into(),
            sha256: sha256.into(),
            replaces: false,
            later: Vec::new(),
            path: self.browser_download_url,
            file: self.name,
            bytes: self.size,
        })
    }
}

/// In debug builds, a stand-in for GitHub can be named to test with.
fn site() -> String {
    let other = std::env::var("MODEL_LAUNCHER_GITHUB");
    let other = other.ok().filter(|_| cfg!(debug_assertions));
    other.unwrap_or_else(|| "https://api.github.com".into())
}

const STRATA: &str = "Niko1221/Strata";

fn repository(engine: Engine) -> &'static str {
    match engine {
        Engine::Basalt => "jesdga95/basalt",
        Engine::Ninfer => "natpate/ninfer-windows",
        Engine::NinferAll => "iamwavecut/ninfer-all",
        Engine::LlamaCpp => "ggml-org/llama.cpp",
        Engine::Relic => "KyokoTanaami/strata-relic",
        Engine::Strata => STRATA,
        // Not one that can be asked for.
        Engine::Other => "",
    }
}

/// The newest release in `repository`.
pub fn ask(repository: &str) -> Result<Answer> {
    ask_for(repository, "latest")
}

fn ask_for(repository: &str, release: &str) -> Result<Answer> {
    let url = format!("{}/repos/{repository}/releases/{release}", site());
    serde_json::from_reader(hub::open_url(&url, 0).context("ask GitHub")?)
        .context("read GitHub's answer")
}

/// The newest release of `engine` for a card of this compute capability.
pub fn latest(engine: Engine, compute: Option<(i32, i32)>) -> Result<Release> {
    let answer = ask(repository(engine))?;
    let assets = match engine {
        Engine::LlamaCpp => builds_of(&answer)?,
        _ => answer.assets,
    };
    let asset = pick(engine, &assets, compute)?;
    let more = runtime_of(&asset, &assets).map(Asset::wanted).transpose()?;
    Ok(Release {
        engine,
        version: answer.tag_name.trim_start_matches('v').into(),
        date: answer.published_at.chars().take(10).collect(),
        notes: answer.html_url,
        archive: asset.wanted()?,
        more,
    })
}

/// llama.cpp has builds several times a day, and a version now and then, which
/// only names the build that it is.
fn builds_of(version: &Answer) -> Result<Vec<Asset>> {
    let note = version
        .assets
        .iter()
        .find(|asset| asset.name == "nightly-tag.txt")
        .context("The newest llama.cpp does not name its build")?;
    let mut tag = String::new();
    hub::open_url(&note.browser_download_url, 0)?
        .take(64)
        .read_to_string(&mut tag)?;
    let tag = tag.trim();
    ensure!(is_plain(tag), "The newest llama.cpp names no build");
    Ok(ask_for(repository(Engine::LlamaCpp), &format!("tags/{tag}"))?.assets)
}

/// The CUDA files that a build of llama.cpp needs, which come by themselves.
fn runtime_of(build: &Asset, assets: &[Asset]) -> Option<Asset> {
    let (_, kind) = build.name.split_once("-bin-win-cuda-")?;
    let name = format!("cudart-llama-bin-win-cuda-{kind}");
    assets.iter().find(|asset| asset.name == name).cloned()
}

/// The archive for this PC.
fn pick(engine: Engine, assets: &[Asset], compute: Option<(i32, i32)>) -> Result<Asset> {
    let suits = |asset: &&Asset| match engine {
        Engine::Basalt => asset.name.ends_with("-windows-x64.zip"),
        Engine::Ninfer => asset.name.contains("-win64-") && asset.name.ends_with(".zip"),
        Engine::NinferAll => {
            asset.name.contains("-windows-x64-")
                && asset.name.ends_with(".7z.001")
                && compute.is_some_and(|compute| lists_card(&asset.name, compute))
        }
        // CUDA 13 left out the cards before the RTX 20.
        Engine::LlamaCpp => {
            let kind = match compute {
                Some(compute) if compute >= (7, 5) => "-bin-win-cuda-13",
                Some(compute) if compute >= (5, 0) => "-bin-win-cuda-12",
                _ => "-bin-win-vulkan-",
            };
            asset.name.starts_with("llama-")
                && asset.name.contains(kind)
                && asset.name.ends_with("-x64.zip")
        }
        Engine::Relic => asset.name.contains("-windows-x64-") && asset.name.ends_with(".zip"),
        // It loads the engine for the card itself.
        Engine::Strata => is_strata(asset),
        Engine::Other => false,
    };
    let asset = assets
        .iter()
        .filter(suits)
        .min_by_key(|asset| asset.size)
        .with_context(|| format!("The newest {} has no version for this PC", engine.name()))?;
    let second = asset.name.replace(".7z.001", ".7z.002");
    ensure!(
        second == asset.name || !assets.iter().any(|a| a.name == second),
        "The newest {} comes in several parts, which this app cannot unpack",
        engine.name()
    );
    Ok(asset.clone())
}

/// Whether it is Strata without its app: its server, and a Python for it.
fn is_strata(asset: &Asset) -> bool {
    asset.name.starts_with("strata-control-") && asset.name.ends_with("-windows-x86_64.zip")
}

/// Whether the name, such as "…-sm75-80-86-89-120a-<commit>.7z.001", lists the
/// card's compute capability.
fn lists_card(name: &str, (major, minor): (i32, i32)) -> bool {
    let card = format!("{major}{minor}");
    name.split_once("-sm").is_some_and(|(_, cards)| {
        cards
            .split('-')
            .take_while(|c| c.len() <= 4)
            .any(|c| c.trim_end_matches('a') == card)
    })
}

fn root(engine: Engine) -> PathBuf {
    files::local()
        .join("ModelLauncher")
        .join("engines")
        .join(engine.folder())
}

pub fn dir(engine: Engine, version: &str) -> PathBuf {
    root(engine).join(version)
}

/// The versions that are installed, in no particular order.
pub fn installed(engine: Engine) -> Vec<String> {
    fs::read_dir(root(engine))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().join(READY).is_file())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect()
}

pub fn remove(engine: Engine, version: &str) -> Result<()> {
    let dir = dir(engine, version);
    // Not whole from here on, whatever happens.
    fs::remove_file(dir.join(READY))?;
    Ok(fs::remove_dir_all(dir)?)
}

pub fn exe(engine: Engine, dir: &Path) -> PathBuf {
    match engine {
        Engine::Basalt => dir.join("bin").join("basalt.exe"),
        Engine::Ninfer | Engine::NinferAll => dir.join("ninfer-serve.exe"),
        Engine::LlamaCpp => dir.join("llama-server.exe"),
        Engine::Relic => dir.join("strata.exe"),
        Engine::Strata => strata::python(dir),
        Engine::Other => PathBuf::new(),
    }
}

/// Where the archive is loaded to, and its version unpacked.
pub fn downloads(engine: Engine) -> PathBuf {
    root(engine)
}

/// Download, check, unpack and set up `version` from `archive`, and `more`.
pub fn install(
    engine: Engine,
    version: &str,
    archive: &Wanted,
    more: Option<&Wanted>,
    control: &Control,
    pause: std::time::Duration,
) -> Result<End> {
    ensure!(
        is_plain(version),
        "The version {version:?} cannot be a folder name"
    );
    let root = root(engine);
    for wanted in std::iter::once(archive).chain(more) {
        let loaded = root.join(&wanted.file);
        // Left by a try that ended later; it was checked then.
        if loaded
            .metadata()
            .is_ok_and(|meta| meta.len() == wanted.bytes)
        {
            control.begin_next(wanted.bytes);
            continue;
        }
        transfer::remove(&loaded)?;
        let open = |file: &Wanted, from| hub::open_url(&file.path, from);
        if transfer::download(wanted, &root, control, open, pause)? == End::Stopped {
            return Ok(End::Stopped);
        }
        control.begin_next(wanted.bytes);
    }
    control.begin_setup();
    let dir = dir(engine, version);
    if dir.exists() {
        fs::remove_dir_all(&dir).with_context(|| format!("delete {}", dir.display()))?;
    }
    unpack(&root.join(&archive.file), &dir)?;
    if let Some(more) = more {
        extract(&root.join(&more.file), &dir)?;
    }
    for wanted in std::iter::once(archive).chain(more) {
        transfer::remove(&root.join(&wanted.file))?;
    }
    ensure!(
        exe(engine, &dir).is_file(),
        "The archive has no {}",
        exe(engine, &dir).display()
    );
    match engine {
        Engine::Basalt => make_python_environment(&dir)?,
        Engine::Relic => add_server(&dir, control, pause)?,
        _ => {}
    }
    fs::write(dir.join(READY), "")?;
    // Parts of downloads of older versions.
    let _ = fs::remove_dir_all(root.join(UNFINISHED));
    Ok(End::Finished)
}

fn is_plain(version: &str) -> bool {
    !version.starts_with('.')
        && !version.is_empty()
        && version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-+".contains(c))
}

/// Unpack into the new folder `dir`, without the one folder that archives
/// often have around everything.
fn unpack(archive: &Path, dir: &Path) -> Result<()> {
    let temp = dir.with_extension("unpacking");
    if temp.exists() {
        fs::remove_dir_all(&temp)?;
    }
    fs::create_dir_all(&temp)?;
    extract(archive, &temp)?;
    let entries: Vec<PathBuf> = fs::read_dir(&temp)?
        .map(|entry| Ok(entry?.path()))
        .collect::<Result<_>>()?;
    match &entries[..] {
        [only] if only.is_dir() => {
            fs::rename(only, dir)?;
            fs::remove_dir(&temp)?;
        }
        _ => fs::rename(&temp, dir)?,
    }
    Ok(())
}

fn extract(archive: &Path, dir: &Path) -> Result<()> {
    // Windows' own, which reads zip and 7z and keeps inside the folder.
    let tar = PathBuf::from(std::env::var_os("SystemRoot").context("no SystemRoot")?)
        .join("System32")
        .join("tar.exe");
    run(Command::new(tar).arg("-xf").arg(archive).arg("-C").arg(dir)).context("unpack the archive")
}

/// The Python that runs strata-relic's server; see [`add_server`].
pub fn relic_python(dir: &Path) -> PathBuf {
    dir.join("control").join("python").join("python.exe")
}

/// strata-relic is only an engine. The release of Strata that it was made from
/// has the server for it, with a Python of its own.
fn add_server(dir: &Path, control: &Control, pause: std::time::Duration) -> Result<()> {
    let about = fs::read_to_string(dir.join("README_WINDOWS.txt")).context("read its README")?;
    let tag = strata_version(&about).context("strata-relic does not say what it was made from")?;
    let asset = ask_for(STRATA, &format!("tags/{tag}"))?
        .assets
        .into_iter()
        .find(is_strata)
        .with_context(|| format!("Strata {tag} has no server for this PC"))?
        .wanted()?;
    let root = root(Engine::Relic);
    let loaded = root.join(&asset.file);
    transfer::remove(&loaded)?;
    let open = |file: &Wanted, from| hub::open_url(&file.path, from);
    let end = transfer::download(&asset, &root, control, open, pause)?;
    ensure!(end == End::Finished, "It was stopped");
    unpack(&loaded, &dir.join("control"))?;
    transfer::remove(&loaded)?;
    ensure!(
        relic_python(dir).is_file(),
        "Strata's server has no {}",
        relic_python(dir).display()
    );
    Ok(())
}

/// From a line such as "Upstream: Niko1221/Strata v0.2.37, 7c98495…".
fn strata_version(about: &str) -> Option<&str> {
    let (_, rest) = about.split_once("Upstream: Niko1221/Strata ")?;
    let tag = rest.split([',', ' ', '\r', '\n']).next()?;
    is_plain(tag).then_some(tag)
}

/// Basalt's server is in Python; uv makes the environment its lock file names.
fn make_python_environment(dir: &Path) -> Result<()> {
    let uv = uv()?;
    run(Command::new(uv)
        .args(["sync", "--no-progress"])
        .current_dir(dir)
        .env_remove("VIRTUAL_ENV"))
    .context("make Basalt's Python environment")
}

/// The user's uv, or else one of the app's own.
fn uv() -> Result<PathBuf> {
    let on_path = std::env::var_os("PATH").and_then(|path| {
        std::env::split_paths(&path)
            .map(|dir| dir.join("uv.exe"))
            .find(|exe| exe.is_file())
    });
    if let Some(uv) = on_path {
        return Ok(uv);
    }
    let home = files::local().join("ModelLauncher").join("engines");
    let own = home.join("uv").join("uv.exe");
    if own.is_file() {
        return Ok(own);
    }
    let asset = ask("astral-sh/uv")?
        .assets
        .into_iter()
        .find(|asset| asset.name == "uv-x86_64-pc-windows-msvc.zip")
        .context("uv has no version for this PC")?
        .wanted()?;
    let loaded = home.join(&asset.file);
    transfer::remove(&loaded)?;
    let open = |file: &Wanted, from| hub::open_url(&file.path, from);
    let pause = std::time::Duration::from_millis(500);
    transfer::download(&asset, &home, &Control::default(), open, pause)?;
    unpack(&loaded, &home.join("uv"))?;
    transfer::remove(&loaded)?;
    Ok(own)
}

/// Run to the end; an error carries the last lines it wrote.
fn run(command: &mut Command) -> Result<()> {
    let output = command.creation_flags(CREATE_NO_WINDOW).output()?;
    if output.status.success() {
        return Ok(());
    }
    let text = String::from_utf8_lossy(&output.stderr);
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    bail!("{}", lines[lines.len().saturating_sub(3)..].join(" "));
}

/// The version of a copy that the user installed, where the engine tells it.
pub fn version_of(engine: Engine, dir: &Path) -> Option<String> {
    let exe = exe(engine, dir);
    if !exe.is_file() {
        return None;
    }
    let version = match engine {
        Engine::Basalt => {
            let output = Command::new(exe)
                .arg("--version")
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .ok()?;
            String::from_utf8(output.stdout).ok()?
        }
        Engine::Ninfer => {
            let text = fs::read_to_string(dir.join("README.txt")).ok()?;
            text.strip_prefix("ninfer-windows ")?
                .split_whitespace()
                .next()?
                .into()
        }
        Engine::NinferAll => {
            #[derive(Deserialize)]
            struct Info {
                version: String,
            }
            let text = fs::read_to_string(dir.join("BUILD-INFO.json")).ok()?;
            serde_json::from_str::<Info>(&text).ok()?.version
        }
        // "version: 1.2.0-dev (build 13593, commit 3d945ca5d)"
        Engine::LlamaCpp => {
            let output = Command::new(exe)
                .arg("--version")
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .ok()?;
            let text = String::from_utf8(output.stderr).ok()?;
            let (_, version) = text.split_once("version: ")?;
            version.lines().next()?.into()
        }
        // "strata-relic v0.1.0 | Windows x64 | CUDA 13"
        Engine::Relic => {
            let text = fs::read_to_string(dir.join("README_WINDOWS.txt")).ok()?;
            let rest = text.strip_prefix("strata-relic ")?;
            rest.split_whitespace().next()?.into()
        }
        // Its releases have another number than what is in them.
        Engine::Strata => {
            let text = fs::read_to_string(dir.join("VERSION")).ok()?;
            format!("engine {}", text.trim())
        }
        Engine::Other => return None,
    };
    let version = version.trim().trim_start_matches('v');
    (!version.is_empty()).then(|| version.to_string())
}

/// Whether NVIDIA's CUDA 13 toolkit is here, whose cuBLAS Basalt needs.
pub fn has_cublas() -> bool {
    std::env::vars_os()
        .filter(|(name, _)| name.to_string_lossy().starts_with("CUDA_PATH"))
        .any(|(_, dir)| {
            let bin = PathBuf::from(dir).join("bin");
            [bin.join("x64"), bin]
                .iter()
                .any(|dir| dir.join("cublas64_13.dll").is_file())
        })
}

/// One thing Basalt needs, and whether this PC has it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Check {
    pub id: String,
    pub status: String,
    pub message: String,
}

/// Let Basalt look at this PC. What depends on a preset is left out.
pub fn doctor(dir: &Path) -> Result<Vec<Check>> {
    #[derive(Deserialize)]
    struct Report {
        checks: Vec<Check>,
    }
    let mut child = Command::new(exe(Engine::Basalt, dir))
        .args(["doctor", "--json"])
        .current_dir(dir)
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .context("start Basalt")?;
    let mut text = String::new();
    if let Some(mut out) = child.stdout.take() {
        out.read_to_string(&mut text)?;
    }
    child.wait()?;
    let report: Report = serde_json::from_str(&text).context("read Basalt's answer")?;
    let general = |check: &Check| {
        !["port", "model", "config", "web_port", "disk"].contains(&check.id.as_str())
    };
    Ok(report.checks.into_iter().filter(general).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assets(names: &[(&str, u64)]) -> Vec<Asset> {
        names
            .iter()
            .map(|(name, size)| Asset {
                name: (*name).into(),
                size: *size,
                digest: Some("sha256:ab".into()),
                browser_download_url: String::new(),
            })
            .collect()
    }

    #[test]
    fn the_smallest_archive_that_knows_the_card_is_picked() {
        let all = assets(&[
            (
                "ninfer-linux-x64-cuda13.4-sm75-80-86-89-120a-babf34efadc3.tar.zst.001",
                6,
            ),
            ("ninfer-windows-x64-cuda12.9-13.4-babf34efadc3.7z.001", 18),
            (
                "ninfer-windows-x64-cuda12.9-sm60-61-70-75-80-86-89-babf34efadc3.7z.001",
                10,
            ),
            (
                "ninfer-windows-x64-cuda13.4-sm75-80-86-89-120a-babf34efadc3.7z.001",
                7,
            ),
        ]);
        let size = |compute| pick(Engine::NinferAll, &all, compute).map(|a| a.size).ok();
        assert_eq!(size(Some((12, 0))), Some(7));
        assert_eq!(size(Some((8, 9))), Some(7));
        assert_eq!(size(Some((6, 1))), Some(10));
        assert_eq!((size(Some((5, 2))), size(None)), (None, None));
    }

    #[test]
    fn an_archive_in_parts_is_refused() {
        let all = assets(&[
            ("ninfer-windows-x64-cuda13.4-sm120a-babf34efadc3.7z.001", 7),
            ("ninfer-windows-x64-cuda13.4-sm120a-babf34efadc3.7z.002", 7),
        ]);
        let err = pick(Engine::NinferAll, &all, Some((12, 0))).err().unwrap();
        assert!(err.to_string().contains("several parts"));
    }

    #[test]
    fn basalt_and_ninfer_have_one_archive_for_windows() {
        let all = assets(&[
            ("basalt-v0.10.0-linux-x64.tar.gz", 1),
            ("basalt-v0.10.0-windows-arm64.zip", 1),
            ("basalt-v0.10.0-windows-x64.zip", 2),
            ("ninfer-windows-0.9.1-win64-cuda131.zip", 3),
        ]);
        let size = |engine| pick(engine, &all, None).unwrap().size;
        assert_eq!((size(Engine::Basalt), size(Engine::Ninfer)), (2, 3));
    }

    #[test]
    fn llama_cpp_has_a_build_for_every_card() {
        let all = assets(&[
            ("cudart-llama-bin-win-cuda-12.4-x64.zip", 1),
            ("cudart-llama-bin-win-cuda-13.5-x64.zip", 2),
            ("llama-b13368-bin-win-cpu-x64.zip", 3),
            ("llama-b13368-bin-win-cuda-12.4-x64.zip", 4),
            ("llama-b13368-bin-win-cuda-13.5-arm64.zip", 5),
            ("llama-b13368-bin-win-cuda-13.5-x64.zip", 6),
            ("llama-b13368-bin-win-vulkan-x64.zip", 7),
        ]);
        let sizes = |compute| {
            let build = pick(Engine::LlamaCpp, &all, compute).unwrap();
            let runtime = runtime_of(&build, &all).map(|asset| asset.size);
            (build.size, runtime)
        };
        assert_eq!(sizes(Some((12, 0))), (6, Some(2)));
        assert_eq!(sizes(Some((6, 1))), (4, Some(1)));
        assert_eq!(sizes(None), (7, None));
    }

    #[test]
    fn strata_relic_says_which_server_it_needs() {
        let about = "strata-relic v0.1.0 | Windows x64\r\n\r\nUpstream: Niko1221/Strata v0.2.37, 7c98495\r\n";
        assert_eq!(strata_version(about), Some("v0.2.37"));
        assert_eq!(strata_version("Upstream: Niko1221/Strata ../x, 7"), None);
        assert_eq!(strata_version("no word of it"), None);
        let all = assets(&[("strata-relic-v0.1.0-windows-x64-cuda13.zip", 1)]);
        assert!(pick(Engine::Relic, &all, Some((8, 6))).is_ok());
    }

    #[test]
    fn a_version_is_only_a_plain_folder_name() {
        assert!(is_plain("0.10.0") && is_plain("2026-12-21.6"));
        assert!(!is_plain("..") && !is_plain(r"a\b") && !is_plain(""));
    }

    #[test]
    fn an_archive_is_unpacked_without_its_outer_folder() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("basalt-v1");
        fs::create_dir_all(source.join("bin")).unwrap();
        fs::write(source.join("bin/basalt.exe"), "x").unwrap();
        let archive = temp.path().join("a.zip");
        let tar = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/tar.exe");
        run(Command::new(tar)
            .args(["-a", "-cf"])
            .arg(&archive)
            .arg("-C")
            .arg(temp.path())
            .arg("basalt-v1"))
        .unwrap();
        let dir = temp.path().join("1.0");
        unpack(&archive, &dir).unwrap();
        assert!(exe(Engine::Basalt, &dir).is_file());
        assert!(unpack(&temp.path().join("none.zip"), &temp.path().join("2.0")).is_err());
    }
}
