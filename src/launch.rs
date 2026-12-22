//! Turns a preset into its engine's command, and checks it can run.

use std::{
    fs::File,
    io::Read as _,
    path::{Path, PathBuf},
};

use crate::{
    apps::{LocalModel, MODEL_ID},
    config::Config,
    engine::Engine,
    engines,
    family::Traits,
    packs,
    preset::{Choice as _, Drafter, Kv, NgramTable, Preset},
    system,
};

pub const HOST: &str = "127.0.0.1";
/// How much of a model file tells its format.
pub const HEAD: usize = 8;

#[derive(Clone, Debug, PartialEq)]
pub struct Launch {
    pub preset: String,
    pub engine: Engine,
    pub exe: PathBuf,
    /// Basalt finds its Python environment from here, ninfer its web page.
    pub dir: PathBuf,
    pub args: Vec<String>,
    /// The engine's own.
    pub port: u16,
    /// The one that apps use; another one if the server is started on request.
    pub public_port: u16,
    /// What the apps that use it are told.
    pub model: LocalModel,
}

impl Launch {
    pub fn new(config: &Config, preset: &Preset) -> Self {
        let dir = config.engine_dir(preset.engine);
        let exe = engines::exe(preset.engine, &dir);
        let traits = config.traits(preset);
        let preset = &traits
            .as_ref()
            .map_or_else(|| preset.clone(), |traits| traits.settled(preset));
        let mut args = match preset.engine {
            Engine::Basalt => basalt_args(config, preset, &traits.unwrap_or_default()),
            _ => ninfer_args(config, preset),
        };
        // Last, where they win over the same option given before.
        args.extend(split_options(&preset.extra_options));
        Self {
            preset: preset.name.clone(),
            engine: preset.engine,
            exe,
            dir,
            args,
            port: config.engine_port(),
            public_port: config.port,
            model: LocalModel {
                port: config.port,
                context: preset.context.0,
                vision: preset.has_vision(),
            },
        }
    }

    /// Whether `other` would start the same server; the preset's name is only
    /// for show.
    pub fn same_server(&self, other: &Self) -> bool {
        self.exe == other.exe && self.args == other.args
    }

    pub fn url(&self) -> String {
        format!("http://{HOST}:{}", self.port)
    }

    /// The address for everyone else.
    pub fn public_url(&self) -> String {
        format!("http://{HOST}:{}", self.public_port)
    }

    /// The command as one line, for the log.
    pub fn command_line(&self) -> String {
        std::iter::once(self.exe.to_string_lossy().into_owned())
            .chain(self.args.iter().cloned())
            .map(|arg| {
                if arg.contains(' ') {
                    format!("\"{arg}\"")
                } else {
                    arg
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// Split at spaces, except inside double quotes.
fn split_options(text: &str) -> Vec<String> {
    let mut options = Vec::new();
    let mut option: Option<String> = None;
    let mut quoted = false;
    for c in text.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                option.get_or_insert_default();
            }
            c if c.is_whitespace() && !quoted => options.extend(option.take()),
            c => option.get_or_insert_default().push(c),
        }
    }
    options.extend(option);
    options
}

/// The arguments being put together: `--flag value` pairs and bare flags.
struct Args(Vec<String>);

impl Args {
    fn pair(mut self, flag: &str, value: impl ToString) -> Self {
        self.0.extend([flag.into(), value.to_string()]);
        self
    }

    fn flag(mut self, flag: &str) -> Self {
        self.0.push(flag.into());
        self
    }
}

/// Basalt refuses to start with an option that is not for its model, so those
/// that only some take depend on `traits`.
fn basalt_args(config: &Config, preset: &Preset, traits: &Traits) -> Vec<String> {
    let pack = config.model_path(preset.engine, &preset.model);
    // Where they are already, else in the engine's own folder.
    let totals = config.model_path(preset.engine, &packs::totals_file(&preset.model));
    let mut args = Args(vec!["serve".into(), pack.to_string_lossy().into()])
        .pair("--alias", MODEL_ID)
        .pair("--max-context", preset.context.0);
    if preset.effective_kv() != Kv::Auto {
        args = args.pair("--kv", preset.effective_kv().label());
    }
    if traits.has_table() {
        let ngram_table = match preset.ngram_table {
            NgramTable::Direct => "direct",
            NgramTable::Ram => "ram",
        };
        args = args.pair("--ple-io", ngram_table);
    }
    if !traits.has_one_slot() {
        args = args.pair("--max-running", preset.parallel);
    }
    if preset.ram_cap_gib > 0 {
        args = args.pair("--resident-budget-gib", preset.ram_cap_gib);
    }
    args = args
        .pair("--host", HOST)
        .pair("--port", config.engine_port())
        // clamp max_tokens to the remaining context instead of a 400.
        .flag("--fit-max-tokens")
        // without it the web console's totals reset on every restart.
        .pair("--totals-file", totals.to_string_lossy());
    if preset.idle_unload_secs.0 > 0 {
        args = args.pair("--idle-unload", preset.idle_unload_secs.0);
    }
    if preset.has_vision() {
        args = args.pair("--vision", "dynamic");
    }
    match preset.drafter {
        Drafter::Dflash2 => args.pair("--drafter", "dflash2"),
        Drafter::Mtp => args.pair("--drafter", "mtp"),
        Drafter::Off => args.pair("--spec", 0),
        Drafter::Own => args,
    }
    .0
}

fn ninfer_args(config: &Config, preset: &Preset) -> Vec<String> {
    let model = config.model_path(preset.engine, &preset.model);
    let mut args = Args(vec![model.to_string_lossy().into()])
        .pair("--model-id", MODEL_ID)
        .pair("--max-context", preset.context.0)
        // for requests that name no limit.
        .pair("--default-max-tokens", 32_768)
        .pair("--max-concurrency", preset.parallel)
        // reads a long new prompt about 13% faster than the default; 8192
        // does not start on a 32 GB card.
        .pair("--prefill-chunk", 4096)
        // so agents sharing a system prompt do not evict each other's.
        .pair("--max-shared-prefixes", 16)
        .pair("--host", HOST)
        .pair("--port", config.engine_port())
        .flag("--cors")
        .flag("--preserve-thinking")
        .pair("--max-pending-requests", 50)
        .pair("--pending-timeout-ms", 3_000_000)
        .pair("--kv-dtype", preset.effective_kv().label());
    // NInfer-all picks its own drafting, and always serves its web page.
    if preset.engine == Engine::Ninfer {
        let (spec, tokens) = match preset.effective_drafter() {
            Drafter::Dflash2 => ("dflash2", 7),
            // 4 was fastest on Qwen3.8; 5 was slower, and can loop there.
            _ if is_qwen38(&preset.model) => ("mtp", 4),
            _ => ("mtp", 5),
        };
        // Its web page is otherwise downloaded again for each models folder.
        let page = config.ninfer_dir.join("models").join("webui");
        args = args
            .pair("--spec", spec)
            .pair("--draft-tokens", tokens)
            .flag("--lm-head-draft")
            .flag("--webui")
            .pair("--webui-dir", page.to_string_lossy());
    }
    if let Some(table) = config.ngram_table(preset.engine, &preset.model) {
        args = args.pair("--ngram-table", table.to_string_lossy());
    }
    if preset.has_vision() {
        args = args.flag("--vision");
    }
    args.0
}

/// Also under the names it has on Hugging Face, such as "Qwen3.8-27B".
fn is_qwen38(file: &str) -> bool {
    file.to_lowercase()
        .replace(['.', '-'], "_")
        .contains("qwen3_8_27b")
}

/// Why `preset` cannot be started, in words for the user. `own_ports` are those
/// this app holds, which a restart frees.
pub fn problem(config: &Config, preset: &Preset, own_ports: &[u16]) -> Option<String> {
    if preset.model.is_empty() {
        return Some("Choose a model for this preset first.".into());
    }
    let launch = Launch::new(config, preset);
    let engine = preset.engine;
    if !launch.exe.is_file() {
        return Some(format!(
            "{} was not found at {}. Install it on the Engines page, or check its folder in Settings.",
            engine.name(),
            launch.exe.display()
        ));
    }
    if engine == Engine::Basalt && !launch.dir.join(".venv").is_dir() {
        return Some(format!(
            "Basalt's Python environment is missing. Run `uv sync` in {}.",
            launch.dir.display()
        ));
    }
    let model = config.model_path(engine, &preset.model);
    if !model.is_file() {
        return Some(format!(
            "The model needs {}, which was not found.",
            model.display()
        ));
    }
    if packs::needs_table(engine, &preset.model)
        && config.ngram_table(engine, &preset.model).is_none()
    {
        return Some("This model needs its n-gram table. Get it on the Models page.".into());
    }
    if engine.is_ninfer() && !loads(engine, &read_head(&model)) {
        return Some(format!("{} {}", preset.model, wrong_version(engine)));
    }
    let port = launch.port;
    if own_ports.contains(&port) {
        return None;
    }
    system::port_owner(port).map(|owner| {
        format!(
            "Port {port} is already used by {owner}. Stop it first, or change the port in Settings."
        )
    })
}

fn read_head(path: &Path) -> [u8; HEAD] {
    let mut head = [0; HEAD];
    let _ = File::open(path).and_then(|mut file| file.read_exact(&mut head));
    head
}

/// Whether the engine loads a file that starts with `head`: a `.ninfer` one has
/// "NINFER" and two bytes for its version, of which only the fork knows 4.
pub fn loads(engine: Engine, head: &[u8; HEAD]) -> bool {
    loads_version(engine, version(head))
}

pub fn version(head: &[u8; HEAD]) -> Option<u16> {
    head.strip_prefix(b"NINFER")
        .map(|v| u16::from_be_bytes([v[0], v[1]]))
}

pub fn loads_version(engine: Engine, version: Option<u16>) -> bool {
    match engine {
        Engine::Basalt => true,
        Engine::Ninfer => version == Some(3),
        Engine::NinferAll => matches!(version, Some(3 | 4)),
    }
}

/// Follows the name of a file that [`loads`] says no to.
pub fn wrong_version(engine: Engine) -> String {
    format!("is not in a format {} loads.", engine.name())
}

#[cfg(test)]
mod tests {
    use std::{fs, net::TcpListener};

    use super::*;
    use crate::preset::{ContextSize, IdleUnload, NATIVE_CONTEXT, Vision};

    fn config() -> Config {
        Config {
            basalt_dir: r"E:\basalt".into(),
            basalt_models_dir: r"E:\basalt-models".into(),
            ninfer_dir: r"E:\ninfer".into(),
            ninfer_all_dir: r"E:\fork".into(),
            ..Config::default()
        }
    }

    fn args(preset: Preset) -> String {
        Launch::new(&config(), &preset).args.join(" ")
    }

    fn shockem() -> Preset {
        Preset {
            model: "Shockem-Qwen4-35B-A3B-Abliterated-NVFP4.basalt".into(),
            ..Preset::default()
        }
    }

    fn ninfer(engine: Engine, model: &str) -> Preset {
        Preset::default().with_model(engine, model.into())
    }

    #[test]
    fn the_default_basalt_command() {
        assert_eq!(
            args(shockem()),
            r"serve E:\basalt-models\Shockem-Qwen4-35B-A3B-Abliterated-NVFP4.basalt --alias qwen-local --max-context 262144 --kv nvfp4 --ple-io direct --max-running 2 --resident-budget-gib 10 --host 127.0.0.1 --port 8081 --fit-max-tokens --totals-file E:\basalt-models\totals-shockem.json --vision dynamic --drafter dflash2"
        );
    }

    #[test]
    fn the_default_ninfer_command() {
        assert_eq!(
            args(ninfer(Engine::Ninfer, "qwen3_8_27b_nvfp4.ninfer")),
            r"E:\ninfer\models\qwen3_8_27b_nvfp4.ninfer --model-id qwen-local --max-context 160000 --default-max-tokens 32768 --max-concurrency 2 --prefill-chunk 4096 --max-shared-prefixes 16 --host 127.0.0.1 --port 8081 --cors --preserve-thinking --max-pending-requests 50 --pending-timeout-ms 3000000 --kv-dtype k8v4 --spec mtp --draft-tokens 4 --lm-head-draft --webui --webui-dir E:\ninfer\models\webui"
        );
    }

    #[test]
    fn the_fork_gets_its_table_and_picks_its_own_drafting() {
        let dir = tempfile::tempdir().unwrap();
        let models = dir.path().join("models");
        fs::create_dir(&models).unwrap();
        fs::write(dir.path().join("ninfer-serve.exe"), "").unwrap();
        let config = Config {
            ninfer_all_dir: dir.path().into(),
            port: 1,
            ..Config::default()
        };
        let preset = ninfer(Engine::NinferAll, "Qwen4-35B-A3B-HC8.ninfer");
        fs::write(models.join(&preset.model), b"NINFER\0\x04").unwrap();
        let why = problem(&config, &preset, &[1]).unwrap();
        assert!(why.contains("n-gram table"));

        for (table, bytes) in [("IQ4", 1), ("BF16", 9), ("Q8", 5)] {
            let name = format!("Qwen4-35B-A3B-ngram-table-{table}.ninfer");
            fs::write(models.join(name), vec![0; bytes]).unwrap();
        }
        assert_eq!(problem(&config, &preset, &[1]), None);
        let line = Launch::new(&config, &preset).args.join(" ");
        assert!(line.contains(r"\models\Qwen4-35B-A3B-ngram-table-BF16.ninfer"));
        assert!(!line.contains("--spec") && !line.contains("--webui"));
    }

    #[test]
    fn a_model_without_the_weights_does_not_get_dflash2_or_vision() {
        let wish = |model| Preset {
            drafter: Drafter::Dflash2,
            vision: Vision::Dynamic,
            ..ninfer(Engine::Ninfer, model)
        };
        let able = args(wish("qwen3_8_27b.ninfer"));
        assert!(able.contains("--spec dflash2 --draft-tokens 7") && able.contains("--vision"));
        let not = args(wish("qwen3_6_35b_a3b.ninfer"));
        assert!(not.contains("--spec mtp --draft-tokens 5") && !not.contains("--vision"));
        let theirs = args(ninfer(Engine::Ninfer, "Some-Qwen3.8-27B-x.ninfer"));
        assert!(theirs.contains("--draft-tokens 4"));
    }

    #[test]
    fn settings_change_the_flags() {
        let line = args(Preset {
            vision: Vision::Off,
            drafter: Drafter::Off,
            idle_unload_secs: IdleUnload(900),
            ..shockem()
        });
        assert!(!line.contains("--vision") && !line.contains("--drafter"));
        assert!(line.contains("--idle-unload 900") && line.ends_with("--spec 0"));
    }

    #[test]
    fn extra_options_come_last_and_may_be_quoted() {
        let extra_options = r#" --gpu 0  --file "C:\a b\c.json" "" "#.into();
        let args = Launch::new(
            &config(),
            &Preset {
                extra_options,
                ..shockem()
            },
        )
        .args;
        let last = &args[args.len() - 5..];
        assert_eq!(last, ["--gpu", "0", "--file", r"C:\a b\c.json", ""]);
    }

    #[test]
    fn a_million_tokens_always_uses_nvfp4() {
        let int8 = Preset {
            kv: Kv::Int8,
            ..shockem()
        };
        assert!(args(int8.clone()).contains("--kv int8"));
        let million = Preset {
            context: ContextSize(NATIVE_CONTEXT),
            ..int8
        };
        assert!(args(million).contains("--kv nvfp4"));
    }

    #[test]
    fn renaming_a_preset_does_not_ask_for_a_restart() {
        let was = Launch::new(&config(), &shockem());
        let renamed = Preset {
            name: "Other".into(),
            ..shockem()
        };
        assert!(was.same_server(&Launch::new(&config(), &renamed)));
        let changed = Preset {
            parallel: 1,
            ..shockem()
        };
        assert!(!was.same_server(&Launch::new(&config(), &changed)));
    }

    #[test]
    fn problems_are_found_in_the_order_to_fix_them() {
        let dir = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind((HOST, 0)).unwrap();
        let config = Config {
            basalt_dir: dir.path().join("engine"),
            basalt_models_dir: dir.path().into(),
            port: listener.local_addr().unwrap().port(),
            ..Config::default()
        };
        let why = |model: &str| {
            let preset = Preset {
                model: model.into(),
                ..Preset::default()
            };
            problem(&config, &preset, &[]).unwrap_or_default()
        };
        assert!(why("").contains("Choose a model"));
        assert!(why("m.basalt").contains("Basalt was not found"));
        fs::create_dir_all(config.basalt_dir.join("bin")).unwrap();
        fs::write(config.basalt_dir.join("bin/basalt.exe"), "").unwrap();
        assert!(why("m.basalt").contains("uv sync"));
        fs::create_dir(config.basalt_dir.join(".venv")).unwrap();
        assert!(why("m.basalt").contains("which was not found"));
        fs::write(dir.path().join("m.basalt"), "").unwrap();
        assert!(why("m.basalt").contains(&format!("(PID {})", std::process::id())));
        drop(listener);
        assert_eq!(why("m.basalt"), "");
    }

    #[test]
    fn a_moved_model_is_found_and_keeps_its_totals() {
        let (own, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let config = Config {
            basalt_models_dir: own.path().into(),
            ..Config::default()
        }
        .with_model_folder(Engine::Basalt, other.path().into());
        let preset = shockem();
        fs::write(other.path().join(&preset.model), "").unwrap();
        let args = Launch::new(&config, &preset).args;
        assert_eq!(Path::new(&args[1]).parent(), Some(other.path()));
        let totals = args
            .iter()
            .find(|arg| arg.contains("totals-shockem"))
            .unwrap();
        assert_eq!(Path::new(totals).parent(), Some(own.path()));
    }

    #[test]
    fn an_old_ninfer_model_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config {
            ninfer_dir: dir.path().into(),
            port: 1,
            ..Config::default()
        };
        fs::create_dir(dir.path().join("models")).unwrap();
        fs::write(dir.path().join("ninfer-serve.exe"), "").unwrap();
        let why = |head: &[u8]| {
            fs::write(dir.path().join("models/m.ninfer"), head).unwrap();
            problem(&config, &ninfer(Engine::Ninfer, "m.ninfer"), &[1])
        };
        assert!(
            why(b"NINFER\0\x02rest")
                .unwrap()
                .contains("format ninfer loads")
        );
        assert!(why(b"short").is_some());
        assert_eq!(why(b"NINFER\0\x03rest"), None);
    }
}
