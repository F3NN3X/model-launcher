//! Turns a preset into its engine's command, and checks it can run.

use std::{
    fs::File,
    io::Read as _,
    path::{Path, PathBuf},
};

use crate::{
    advice::{self, Sampling},
    apps::LocalModel,
    config::{self, Config},
    engine::Engine,
    engines,
    family::Traits,
    files, gguf, packs,
    preset::{Choice as _, Drafter, Kv, NgramTable, Preset},
    remote::{self, Remote},
    secrets::{self, Secret},
    strata, system,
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
    /// The engine's own, which it gets when it starts; see
    /// [`on_port`](Launch::on_port).
    pub port: u16,
    /// The one that apps use, where the app itself is; see `door`.
    pub public_port: u16,
    /// What the apps that use it are told.
    pub model: LocalModel,
    /// Where it is, if this app does not run it. The key is only there for a
    /// start; see [`with_key`](Launch::with_key).
    pub remote: Option<Remote>,
}

impl Launch {
    pub fn new(config: &Config, preset: &Preset) -> Self {
        let dir = config.engine_dir(preset.engine);
        let exe = match preset.engine {
            Engine::Relic => engines::relic_python(&dir),
            engine => engines::exe(engine, &dir),
        };
        let traits = config.traits(preset);
        let preset = &traits
            .as_ref()
            .map_or_else(|| preset.clone(), |traits| traits.settled(preset));
        let mut args = match preset.engine {
            Engine::Basalt => basalt_args(config, preset, &traits.clone().unwrap_or_default()),
            Engine::Ninfer | Engine::NinferAll => ninfer_args(config, preset),
            Engine::LlamaCpp if traits.as_ref().is_some_and(Traits::embeds) => {
                embedding_args(config, preset)
            }
            Engine::LlamaCpp => llama_args(config, preset),
            Engine::Relic => relic_args(config, preset),
            Engine::Strata => strata_args(config, preset),
            Engine::Other => Vec::new(),
        };
        // Last, where they win over the same option given before.
        args.extend(split_options(&preset.extra_options));
        let remote = remote::parse(&preset.server).ok();
        let remote = remote
            .filter(|_| preset.engine == Engine::Other)
            .map(|(host, port)| Remote {
                host,
                port,
                model: preset.model.clone(),
                key: None,
            });
        Self {
            preset: preset.name.clone(),
            engine: preset.engine,
            exe,
            dir,
            args,
            port: config.port,
            public_port: config.port,
            model: LocalModel {
                id: config.id_of(preset).into(),
                port: config.port,
                context: preset.context.0,
                vision: preset.has_vision(),
                embeds: traits.as_ref().is_some_and(Traits::embeds),
            },
            remote,
        }
    }

    /// Whether `other` would start the same server; the preset's name is only
    /// for show, and the engine's port does not matter to anyone.
    pub fn same_server(&self, other: &Self) -> bool {
        let place = |launch: &Self| {
            let remote = launch.remote.as_ref();
            remote.map(|r| (r.host.clone(), r.port, r.model.clone()))
        };
        self.exe == other.exe
            && self.public_port == other.public_port
            && self.model.id == other.model.id
            && self.other_args().eq(other.other_args())
            && place(self) == place(other)
    }

    /// Where the engine's port is in the arguments.
    fn port_ix(&self) -> Option<usize> {
        Some(self.args.iter().position(|arg| arg == "--port")? + 1)
    }

    fn other_args(&self) -> impl Iterator<Item = &String> {
        let port = self.port_ix();
        let args = self.args.iter().enumerate();
        args.filter_map(move |(ix, arg)| (Some(ix) != port).then_some(arg))
    }

    /// The same, but on another port of its own.
    pub fn on_port(mut self, port: u16) -> Self {
        if let Some(arg) = self.port_ix().and_then(|ix| self.args.get_mut(ix)) {
            *arg = port.to_string();
        }
        Self { port, ..self }
    }

    /// The same, with the key that its server asks for.
    pub fn with_key(mut self) -> Self {
        if let Some(remote) = &mut self.remote {
            let address = remote::address(&remote.host, remote.port);
            remote.key = secrets::read(Secret::Server(address));
        }
        self
    }

    /// The server's own address.
    pub fn url(&self) -> String {
        match &self.remote {
            Some(remote) => remote::address(&remote.host, remote.port),
            None => format!("http://{HOST}:{}", self.port),
        }
    }

    /// The address for everyone else.
    pub fn public_url(&self) -> String {
        format!("http://{HOST}:{}", self.public_port)
    }

    /// Put in place what the command needs of this app's own.
    pub fn prepare(&self) -> anyhow::Result<()> {
        match self.engine {
            Engine::Relic => files::write_atomic(&relic_script(), RELIC),
            Engine::Strata => strata::prepare(),
            _ => Ok(()),
        }
    }

    /// The command as one line, for the log.
    pub fn command_line(&self) -> String {
        if let Some(remote) = &self.remote {
            return format!("[launcher] using {remote:?}");
        }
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
        .pair("--alias", config.id_of(preset))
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
        .pair("--port", config.port)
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
        Drafter::Own | Drafter::File => args,
    }
    .0
}

fn ninfer_args(config: &Config, preset: &Preset) -> Vec<String> {
    let model = config.model_path(preset.engine, &preset.model);
    let mut args = Args(vec![model.to_string_lossy().into()])
        .pair("--model-id", config.id_of(preset))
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
        .pair("--port", config.port)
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
    if let Some(table) = config.companion(preset.engine, &preset.model) {
        args = args.pair("--ngram-table", table.to_string_lossy());
    }
    if preset.has_vision() {
        args = args.flag("--vision");
    }
    args.0
}

/// How many layers go on the card is left to llama.cpp, which fits them to the
/// memory that is free.
fn llama_args(config: &Config, preset: &Preset) -> Vec<String> {
    let model = config.model_path(preset.engine, &preset.model);
    let mut args = Args(vec!["--model".into(), model.to_string_lossy().into()])
        .pair("--alias", config.id_of(preset))
        .pair("--ctx-size", preset.context.0)
        .pair("--parallel", preset.parallel)
        // else each request only gets its part of the context.
        .flag("--kv-unified")
        .pair("--cache-type-k", preset.kv.label())
        .pair("--cache-type-v", preset.kv.label())
        .pair("--host", HOST)
        .pair("--port", config.port);
    if preset.drafter == Drafter::Mtp {
        args = args.pair("--spec-type", "draft-mtp");
    }
    if preset.drafter == Drafter::File
        && let Some(draft) = config.draft_model(preset.engine, &preset.model)
    {
        args = args.pair("--model-draft", draft.to_string_lossy());
        // It finds the other kinds out by itself.
        if draft
            .file_name()
            .is_some_and(|file| packs::is_mtp(&file.to_string_lossy()))
        {
            args = args.pair("--spec-type", "draft-mtp");
        }
    }
    if !preset.lora.is_empty() {
        let lora = config.model_path(preset.engine, &preset.lora);
        args = args.pair("--lora", lora.to_string_lossy());
    }
    for (name, value) in preset.sampling.iter().flat_map(Sampling::values) {
        args = args.pair(&format!("--{name}"), value);
    }
    let template = preset.template.as_deref().map(advice::template_path);
    if let Some(template) = template.filter(|path| path.is_file()) {
        args = args.pair("--chat-template-file", template.to_string_lossy());
    }
    if preset.has_vision()
        && let Some(projector) = config.companion(preset.engine, &preset.model)
    {
        args = args.pair("--mmproj", projector.to_string_lossy());
    }
    args.0
}

/// What runs strata-relic: it has no server of its own.
const RELIC: &str = include_str!("relic.py");

fn relic_script() -> PathBuf {
    files::local().join("ModelLauncher").join("relic.py")
}

fn relic_args(config: &Config, preset: &Preset) -> Vec<String> {
    let model = config.model_path(preset.engine, &preset.model);
    let mut args = Args(vec![relic_script().to_string_lossy().into()])
        .pair("--model", model.to_string_lossy());
    if let Some(table) = config.companion(preset.engine, &preset.model) {
        args = args.pair("--table", table.to_string_lossy());
    }
    if preset.drafter == Drafter::Dflash2
        && let Some(draft) = config.draft_model(preset.engine, &preset.model)
    {
        args = args.pair("--draft", draft.to_string_lossy());
    }
    args.pair("--model-id", config.id_of(preset))
        .pair("--max-context", preset.context.0)
        .pair("--kv", preset.kv.label())
        .pair("--host", HOST)
        .pair("--port", config.port)
        .0
}

/// What is left out is Strata's to decide, by the model and the card.
fn strata_args(config: &Config, preset: &Preset) -> Vec<String> {
    let model = config.model_path(preset.engine, &preset.model);
    let vision = if preset.has_vision() { "on" } else { "off" };
    let args = Args(strata::args("serve"))
        .pair("--file", model.to_string_lossy())
        .pair("--model-id", config.id_of(preset))
        .pair("--host", HOST)
        .pair("--port", config.port)
        .pair("--context", preset.context.0)
        .pair("--vision", vision);
    match preset.drafter {
        Drafter::Off => args.pair("--drafting", "off").0,
        _ => args.0,
    }
}

/// For a model that makes text searchable. Many of these read a text in one go,
/// so as much of it as fits in the context has to be one batch.
fn embedding_args(config: &Config, preset: &Preset) -> Vec<String> {
    let model = config.model_path(preset.engine, &preset.model);
    Args(vec!["--model".into(), model.to_string_lossy().into()])
        .flag("--embedding")
        .pair("--alias", config.id_of(preset))
        .pair("--ctx-size", preset.context.0)
        .pair("--batch-size", preset.context.0)
        .pair("--ubatch-size", preset.context.0)
        .pair("--parallel", preset.parallel)
        .flag("--kv-unified")
        .pair("--host", HOST)
        .pair("--port", config.port)
        .0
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
    if let Some(why) = id_problem(config, preset) {
        return Some(why);
    }
    let launch = Launch::new(config, preset);
    if launch.model.embeds && config.is_shared(preset) {
        return Some(
            "This model does not chat. Give the preset a model id of its own under More settings."
                .into(),
        );
    }
    let taken = |port: u16| {
        if own_ports.contains(&port) {
            return None;
        }
        system::port_owner(port).map(|owner| {
            format!(
                "Port {port} is already used by {owner}. Stop it first, or change the port in Settings."
            )
        })
    };
    let engine = preset.engine;
    if engine == Engine::Other {
        return match remote::parse(&preset.server) {
            Err(why) => Some(format!("{why}.")),
            Ok((host, port)) if port == config.port && remote::is_here(&host) => {
                Some("That is this app's own address.".into())
            }
            Ok(_) => taken(launch.public_port),
        };
    }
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
    // strata-relic only reads the first.
    if let Some(missing) = packs::missing_part(&model).filter(|_| engine != Engine::Relic) {
        return Some(format!(
            "The model needs {}, which was not found.",
            missing.display()
        ));
    }
    let lora = config.model_path(engine, &preset.lora);
    if engine == Engine::LlamaCpp && !preset.lora.is_empty() && !lora.is_file() {
        return Some(format!(
            "The LoRA adapter {} was not found. Choose another under More settings.",
            preset.lora
        ));
    }
    if packs::needs_table(engine, &preset.model)
        && config.companion(engine, &preset.model).is_none()
    {
        return Some("This model needs its n-gram table. Get it on the Models page.".into());
    }
    if engine == Engine::Relic
        && preset.drafter == Drafter::Dflash2
        && config.draft_model(engine, &preset.model).is_none()
    {
        return Some("The DFlash 2 file for drafting was not found. Get it on the Models page, or turn Drafting off under More settings.".into());
    }
    if engine != Engine::Basalt && !loads(engine, &read_head(&model)) {
        return Some(format!("{} {}", preset.model, wrong_version(engine)));
    }
    // The engine itself gets a port that is free.
    taken(launch.public_port)
}

/// Why apps could not tell `preset` from others by its name.
fn id_problem(config: &Config, preset: &Preset) -> Option<String> {
    let id = config.id_of(preset);
    if !config::is_model_id(id) {
        return Some(format!(
            "“{id}” cannot be a model id. Use up to 64 letters, digits and . _ - : /"
        ));
    }
    let other = config
        .presets
        .iter()
        .filter(|_| !config.is_shared(preset))
        .find(|other| other.name != preset.name && config.id_of(other) == id)?;
    Some(format!(
        "The preset “{}” is also served as {id}. Give one of them another model id.",
        other.name
    ))
}

fn read_head(path: &Path) -> [u8; HEAD] {
    let mut head = [0; HEAD];
    let _ = File::open(path).and_then(|mut file| file.read_exact(&mut head));
    head
}

/// Whether the engine loads a file that starts with `head`: a `.ninfer` one has
/// "NINFER" and two bytes for its version, of which only the fork knows 4.
pub fn loads(engine: Engine, head: &[u8; HEAD]) -> bool {
    match engine {
        Engine::LlamaCpp | Engine::Relic => head.starts_with(gguf::MAGIC),
        Engine::Strata => head.starts_with(b"{"),
        _ => loads_version(engine, version(head)),
    }
}

pub fn version(head: &[u8; HEAD]) -> Option<u16> {
    head.strip_prefix(b"NINFER")
        .map(|v| u16::from_be_bytes([v[0], v[1]]))
}

pub fn loads_version(engine: Engine, version: Option<u16>) -> bool {
    match engine {
        Engine::Basalt | Engine::LlamaCpp | Engine::Relic | Engine::Strata | Engine::Other => true,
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
            llama_dir: r"E:\llama".into(),
            model_id: "my-model".into(),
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
            r"serve E:\basalt-models\Shockem-Qwen4-35B-A3B-Abliterated-NVFP4.basalt --alias my-model --max-context 262144 --kv nvfp4 --ple-io direct --max-running 2 --resident-budget-gib 10 --host 127.0.0.1 --port 8081 --fit-max-tokens --totals-file E:\basalt-models\totals-shockem.json --vision dynamic --drafter dflash2"
        );
    }

    #[test]
    fn the_default_ninfer_command() {
        assert_eq!(
            args(ninfer(Engine::Ninfer, "qwen3_8_27b_nvfp4.ninfer")),
            r"E:\ninfer\models\qwen3_8_27b_nvfp4.ninfer --model-id my-model --max-context 160000 --default-max-tokens 32768 --max-concurrency 2 --prefill-chunk 4096 --max-shared-prefixes 16 --host 127.0.0.1 --port 8081 --cors --preserve-thinking --max-pending-requests 50 --pending-timeout-ms 3000000 --kv-dtype k8v4 --spec mtp --draft-tokens 4 --lm-head-draft --webui --webui-dir E:\ninfer\models\webui"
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
    fn strata_is_told_the_model_and_what_the_user_chose() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config {
            models_folder: Some(dir.path().into()),
            ..Config::default()
        };
        let preset = Preset {
            extra_options: "--parallel 2".into(),
            ..Preset::default().with_model(Engine::Strata, "strata-m.json".into())
        };
        let launch = Launch::new(&config, &preset);
        assert_eq!(launch.exe, launch.dir.join("python").join("python.exe"));
        let line = launch.args.join(" ");
        assert!(line.contains(" serve --home "), "{line}");
        assert!(line.contains("strata-m.json --model-id local-model --host 127.0.0.1"));
        assert!(
            line.ends_with("--context 131072 --vision on --parallel 2"),
            "{line}"
        );
        let plain = Preset {
            drafter: Drafter::Off,
            ..preset
        };
        let line = Launch::new(&config, &plain).args.join(" ");
        assert!(line.contains("--drafting off --parallel 2"), "{line}");
    }

    #[test]
    fn strata_relic_gets_its_table_and_draft_model() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config {
            models_folder: Some(dir.path().join("models")),
            relic_dir: dir.path().into(),
            port: 1,
            ..config()
        };
        let own = config.models_dir(Engine::Relic);
        fs::create_dir_all(&own).unwrap();
        let python = engines::relic_python(dir.path());
        fs::create_dir_all(python.parent().unwrap()).unwrap();
        fs::write(python, "").unwrap();
        let model = "Qwen4-35B-A3B-GSQ-RCO-IQ3_XXS-00001-of-00002.gguf";
        fs::write(own.join(model), "GGUF\0\0\0\0").unwrap();
        let preset = Preset::default().with_model(Engine::Relic, model.into());
        let why = |preset: &Preset| problem(&config, preset, &[1]);
        assert!(why(&preset).unwrap().contains("n-gram table"));
        fs::write(own.join("Qwen4-35B-A3B-engram-Q5_1.gguf_file"), "").unwrap();
        assert!(why(&preset).unwrap().contains("DFlash 2"));
        let without = Preset {
            drafter: Drafter::Off,
            ..preset.clone()
        };
        assert_eq!(why(&without), None);
        fs::write(own.join("Qwen4-35B-A3B-DFlash2.pack"), "").unwrap();
        assert_eq!(why(&preset), None);

        let launch = Launch::new(&config, &preset);
        let path = |file: &str| own.join(file).display().to_string();
        assert_eq!(
            launch.args[1..].join(" "),
            format!(
                "--model {} --table {} --draft {} --model-id my-model --max-context 131072 --kv q4_0 --host 127.0.0.1 --port 1",
                path(model),
                path("Qwen4-35B-A3B-engram-Q5_1.gguf_file"),
                path("Qwen4-35B-A3B-DFlash2.pack")
            )
        );
        assert!(!launch.model.vision);
        let args = Launch::new(&config, &without).args.join(" ");
        assert!(!args.contains("--draft"));
    }

    #[test]
    fn the_llama_cpp_command_has_the_image_reader_that_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config {
            models_folder: Some(dir.path().into()),
            ..config()
        };
        let own = config.models_dir(Engine::LlamaCpp);
        fs::create_dir_all(&own).unwrap();
        fs::write(own.join("Mini-Q4_K_M.gguf"), "").unwrap();
        let preset = Preset::default().with_model(Engine::LlamaCpp, "Mini-Q4_K_M.gguf".into());
        let args = || Launch::new(&config, &preset).args[2..].join(" ");
        let usual = "--alias my-model --ctx-size 32768 --parallel 2 --kv-unified --cache-type-k q8_0 --cache-type-v q8_0 --host 127.0.0.1 --port 8081";
        assert_eq!(args(), usual);
        let projector = own.join("mmproj-Mini-F16.gguf");
        fs::write(&projector, "").unwrap();
        assert_eq!(args(), format!("{usual} --mmproj {}", projector.display()));
    }

    #[test]
    fn llama_cpp_gets_the_draft_model_and_the_advice() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config {
            models_folder: Some(dir.path().into()),
            ..config()
        };
        let own = config.models_dir(Engine::LlamaCpp);
        fs::create_dir_all(&own).unwrap();
        let preset = Preset {
            drafter: Drafter::File,
            sampling: Some(Sampling {
                temperature: Some(0.7),
                top_k: Some(20.),
                ..Sampling::default()
            }),
            ..Preset::default().with_model(Engine::LlamaCpp, "Mini-Q4_K_M.gguf".into())
        };
        let line = || Launch::new(&config, &preset).args.join(" ");
        assert!(line().ends_with("--temp 0.7 --top-k 20") && !line().contains("draft"));
        fs::write(own.join("dflash-Mini-Q8_0.gguf"), "").unwrap();
        assert!(line().contains("dflash-Mini-Q8_0.gguf") && !line().contains("--spec-type"));
        fs::remove_file(own.join("dflash-Mini-Q8_0.gguf")).unwrap();
        fs::write(own.join("mtp-Mini-Q8_0.gguf"), "").unwrap();
        assert!(line().contains("mtp-Mini-Q8_0.gguf --spec-type draft-mtp"));
    }

    #[test]
    fn llama_cpp_makes_text_searchable_or_uses_an_adapter() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config {
            models_folder: Some(dir.path().into()),
            llama_dir: dir.path().into(),
            port: 1,
            ..config()
        };
        let own = config.models_dir(Engine::LlamaCpp);
        fs::create_dir_all(&own).unwrap();
        fs::write(dir.path().join("llama-server.exe"), "").unwrap();
        let write = |name: &str, bytes| fs::write(own.join(name), bytes).unwrap();
        write(
            "e.gguf",
            gguf::tests::file("bert", &[("pooling_type", 1), ("context_length", 512)]),
        );
        write("m.gguf", gguf::tests::file("qwen35", &[]));
        let preset = |model: &str| Preset::default().with_model(Engine::LlamaCpp, model.into());
        let launch = Launch::new(&config, &preset("e.gguf"));
        assert!(launch.model.embeds);
        let why = problem(&config, &preset("e.gguf"), &[1]).unwrap();
        assert!(why.contains("does not chat"), "{why}");
        let line = launch.args.join(" ");
        assert!(
            line.contains("--embedding") && line.contains("--ubatch-size 512"),
            "{line}"
        );

        let with_lora = Preset {
            lora: "style.gguf".into(),
            ..preset("m.gguf")
        };
        let why = problem(&config, &with_lora, &[1]).unwrap();
        assert!(why.contains("style.gguf"), "{why}");
        write("style.gguf", gguf::tests::adapter("qwen35"));
        assert_eq!(problem(&config, &with_lora, &[1]), None);
        let launch = Launch::new(&config, &with_lora);
        assert!(launch.args.join(" ").contains("--lora") && !launch.model.embeds);
        let other = with_lora.with_model(Engine::LlamaCpp, "e.gguf".into());
        assert_eq!(other.lora, "");
    }

    #[test]
    fn a_preset_with_its_own_name_runs_on_any_port() {
        let own = Preset {
            own_id: "small".into(),
            ..shockem()
        };
        let launch = Launch::new(&config(), &own);
        assert_eq!(launch.model.id, "small");
        let elsewhere = launch.clone().on_port(9000);
        assert!(elsewhere.args.join(" ").contains("--alias small"));
        assert!(elsewhere.args.join(" ").contains("--port 9000") && elsewhere.port == 9000);
        assert!(launch.same_server(&elsewhere));
        assert!(!launch.same_server(&Launch::new(&config(), &shockem())));

        let two = Config {
            presets: ["a", "b"]
                .map(|name| Preset {
                    name: name.into(),
                    ..own.clone()
                })
                .into(),
            ..config()
        };
        let why = problem(&two, &two.presets[0], &[]).unwrap();
        assert!(why.contains("“b”"), "{why}");
        let bad = Preset {
            own_id: "a b".into(),
            ..own
        };
        assert!(problem(&config(), &bad, &[]).unwrap().contains("model id"));
    }

    #[test]
    fn a_server_elsewhere_needs_an_address_that_is_not_this_app() {
        let at = |server: &str| {
            let preset = Preset {
                server: server.into(),
                ..Preset::default().with_model(Engine::Other, "llama3:8b".into())
            };
            let config = Config {
                port: 1,
                ..config()
            };
            let remote = Launch::new(&config, &preset).remote;
            (remote, problem(&config, &preset, &[1]))
        };
        let (remote, why) = at("http://192.168.1.5:11434");
        assert_eq!(why, None);
        assert_eq!(remote.unwrap().model, "llama3:8b");
        assert!(at("http://localhost:1").1.unwrap().contains("own address"));
        assert!(at("https://a").1.is_some() && at("").1.is_some());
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
