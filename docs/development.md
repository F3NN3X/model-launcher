# Development

Build, test, script the window, and release

[Back to README](../README.md) · [All docs](README.md)

## Build

Needs Windows, and Rust 1.100 or newer with the MSVC toolchain.

```powershell
$env:RUSTC_WRAPPER = ''   # sccache fails on gpui-component (os error 206)
cargo build --release     # target\release\model-launcher.exe
```

## Test

```powershell
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

The tests need no engine, no model and no network. Three of them watch over more than code:

- `help::tests::labels_are_those_of_the_app`: a label that the Help names has to be in the app. Change the Help along with the label.
- `help::tests::every_topic_is_in_one_group`: a new topic has to be on the page.
- `glyphs::tests::no_icon_stays_blank`: only a part of the icons ships with the kit. Add one that is missing to the list in `src/glyphs.rs`.

## Try it without touching your own settings

Set `MODEL_LAUNCHER_HOME` to a folder to have a debug build use it in place of your home folder, for its own settings, those of the other apps, and its keys. It then also runs beside a normal copy. Give it another port than your own copy in its `AppData\Local\ModelLauncher\config.toml`.

```powershell
$env:MODEL_LAUNCHER_HOME = 'C:\temp\launcher-home'
cargo run
```

## Script the window

The kit's driver clicks through and takes pictures of a debug build. It reads one command per line:

```powershell
$env:GPUI_KIT_DRIVER = 'stdin'
"wait 1000`nclick label:`"Help`"`nwait 300`nscreenshot shot.png" | cargo run --features driver
```

`click` finds things by the names that screen readers get, so give every control one. `GPUI_KIT_DRIVER_SIZE`, such as `1000x900`, sets the size of the window. The pictures in `docs` were made this way.

## Where to write what

| Change | Also update |
| --- | --- |
| A feature or setting | The topic in `src/help.rs`, the page in `docs`, and *Unreleased* in `CHANGELOG.md` |
| A key in `config.toml` | [Settings and files](settings.md#configtoml). Give it a default, so that older files still load |
| Another app to keep up to date | `src/apps.rs`, [Apps](apps.md) and the Help |
| An option that the app always gives an engine | [Engines and servers](engines.md#what-the-app-tells-them) |

## Release

1. Run the tests above.
2. Set the version in `Cargo.toml`, and build once so that `Cargo.lock` has it too.
3. In `CHANGELOG.md`, move what is under *Unreleased* to a heading with the version and the date, such as `## [X.Y.Z] - 2026-12-31`, and add its address at the end of the file. It becomes the notes of the release; `installer\notes.ps1 -Version X.Y.Z` writes them to `target\notes.md` to look at first.
4. Commit, and push `main`.
5. Tag it with the same version and push the tag: `git tag vX.Y.Z`, then `git push origin vX.Y.Z`.

The tag starts `.github/workflows/release.yml`, which tests, builds, makes the installer and publishes it as a release. That takes some minutes. It stops if the tag is not the version in `Cargo.toml`, or if `CHANGELOG.md` has no section for it.

Installed copies offer the new version at their next start, so a release that is out cannot be taken back. Fix it with a newer one.

If the run fails before *Publish*, there is no release yet. Fix the cause on `main`, then move the tag:

```powershell
git push origin :refs/tags/vX.Y.Z
git tag -d vX.Y.Z
git tag vX.Y.Z
git push origin vX.Y.Z
```

### The installer by hand

With [Inno Setup](https://jrsoftware.org/isinfo.php), after a release build:

```powershell
iscc /DVersion=X.Y.Z installer\setup.iss   # target\installer
```

With `/DTest` it makes one that stands beside the real app, to try out updating.

### Signing

GitHub also signs the app and its installer once [SignPath](https://signpath.org), which is free for open source, has accepted the project. It needs:

- in the repository, the variable `SIGNPATH_ORGANIZATION` and the secret `SIGNPATH_TOKEN`
- at SignPath, a project `model-launcher` with the policy `release-signing` and the artifact configurations `app` and `installer`

Without the variable those steps are left out. With it, someone has to approve each request at SignPath within half an hour.

### winget

Each release run also makes the manifests for winget, as the artifact `winget` of the run. To hand them in, unpack it and run `wingetcreate submit <folder>`.

## Code

[How it works](how-it-works.md) tells how the parts play together.

| File | What it does |
| --- | --- |
| `src/engine.rs` | The engines |
| `src/family.rs` | What each kind of model accepts and runs best with |
| `src/gguf.rs` | Reads what a `.gguf` model says about itself |
| `src/preset.rs` | A preset and the choices for each setting, with their texts |
| `src/engines.rs` | Installs and updates engines |
| `src/packs.rs` | Finds models; names and abilities of the known ones |
| `src/hub.rs` | Searches Hugging Face and reads files from it |
| `src/advice.rs` | Sampling and chat template from a model's page |
| `src/secrets.rs` | The Hugging Face token and the keys |
| `src/origins.rs` | Where models came from, to find newer versions |
| `src/fit.rs` | Whether a model runs on this PC |
| `src/transfer.rs`, `src/jobs.rs` | Downloads and moves, and the list of them |
| `src/launch.rs` | Builds an engine's command and checks it can run |
| `src/process.rs` | Runs it in a job object, reads its output, stops it |
| `src/server.rs` | The server's status, speed, log and lifecycle |
| `src/bench.rs` | The speed test |
| `src/trial.rs` | The test for coding |
| `src/tune.rs` | Which settings to try, and which are the fastest |
| `src/gate.rs` | Lets other devices in, with the key |
| `src/door.rs` | Stands at the server's address: picks the model, starts it on request |
| `src/request.rs` | Reads and changes the model in a request |
| `src/watch.rs` | What the last requests were like |
| `src/live.rs` | The question and answer for the live window |
| `src/relic.py` | Prepares the model for strata-relic and runs its server |
| `src/strata.rs`, `src/strata_run.py` | Strata's list of models, loading and deleting one, and its server |
| `src/remote.rs` | Servers that this app does not run |
| `src/relay.rs` | Passes requests on, for both of these |
| `src/usage.rs` | Counts requests and tokens per day and preset |
| `src/report.rs` | Takes private things out of a report |
| `src/claude.rs`, `src/aider.rs` | Open Claude Code and Aider on the model |
| `src/preset_file.rs` | Presets in a file of their own |
| `src/updates.rs`, `installer/` | Newer versions of the app, and its installer |
| `src/apps.rs` | The `local` entry in other apps' settings |
| `src/config.rs`, `src/files.rs` | The settings file, folders and safe writing |
| `src/tray.rs`, `src/instance.rs`, `src/startup.rs` | Tray, single copy, autostart |
| `src/monitor.rs`, `src/system.rs` | Memory in use, and who holds a port |
| `src/view.rs`, `src/view/` | The window |
| `src/help.rs` | The texts of the Help page |
| `src/glyphs.rs` | The icons that ship with the app |
| `src/ui.rs` | Colours, type scale and the card and row building blocks |
