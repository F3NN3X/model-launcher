//! A preset: one model and how its engine should serve it.

use serde::{Deserialize, Serialize};

use sha2::{Digest as _, Sha256};

use crate::{
    advice::Sampling, bench::Speed, engine::Engine, family::Traits, packs, remote, trial::Skills,
};

/// A setting picked from a fixed list, which depends on the engine.
pub trait Choice: Copy + PartialEq + 'static {
    fn options(engine: Engine) -> &'static [Self];
    /// Those that the model takes. `traits` are only of Basalt's models.
    fn offered(engine: Engine, _: &Traits) -> Vec<Self> {
        Self::options(engine).to_vec()
    }
    fn label(self) -> &'static str;
    /// What picking it means, shown under the setting's title.
    fn about(self, engine: Engine) -> &'static str;
}

/// Qwen4's native context, and the largest one offered.
pub const NATIVE_CONTEXT: u32 = 1_048_576;
/// The largest context whose uncompressed KV cache fits a 32 GB card.
const BF16_CONTEXT: u32 = 150_000;

/// The most tokens a conversation can hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ContextSize(pub u32);

impl Choice for ContextSize {
    fn options(engine: Engine) -> &'static [Self] {
        match engine {
            Engine::Basalt => &[
                Self(32_768),
                Self(65_536),
                Self(131_072),
                Self(160_000),
                Self(262_144),
                Self(524_288),
                Self(NATIVE_CONTEXT),
            ],
            Engine::Relic | Engine::Strata => &[
                Self(32_768),
                Self(65_536),
                Self(131_072),
                Self(262_144),
                Self(524_288),
            ],
            Engine::LlamaCpp | Engine::Other => &[
                Self(8_192),
                Self(16_384),
                Self(32_768),
                Self(65_536),
                Self(131_072),
                Self(262_144),
                Self(524_288),
                Self(NATIVE_CONTEXT),
            ],
            _ => &[
                Self(32_000),
                Self(64_000),
                Self(100_000),
                Self(160_000),
                Self(200_000),
                Self(262_000),
            ],
        }
    }

    fn offered(engine: Engine, traits: &Traits) -> Vec<Self> {
        let mut sizes = Self::options(engine).to_vec();
        if !engine.is_ninfer() && engine != Engine::Other {
            sizes.retain(|size| size.0 <= traits.max_context());
        }
        sizes
    }

    fn label(self) -> &'static str {
        match self.0 {
            8_192 => "8,192",
            16_384 => "16,384",
            32_000 => "32,000",
            32_768 => "32,768",
            64_000 => "64,000",
            65_536 => "65,536",
            100_000 => "100,000",
            131_072 => "131,072",
            160_000 => "160,000",
            200_000 => "200,000",
            262_000 => "262,000",
            262_144 => "262,144",
            524_288 => "524,288",
            NATIVE_CONTEXT => "1,048,576",
            _ => "Custom",
        }
    }

    fn about(self, engine: Engine) -> &'static str {
        match self.0 {
            _ if engine == Engine::Other => {
                "Tokens. What apps are told; the server has its own setting"
            }
            131_072.. if engine == Engine::LlamaCpp => {
                "Tokens. All the memory for it is taken at the start"
            }
            8_192 | 16_384 => "Tokens. For short chats; too short for coding tools",
            32_000 | 32_768 => "Tokens. For chats; too short for coding tools",
            64_000 | 65_536 => "Tokens. For chats and short coding sessions",
            100_000 => "Tokens. Leaves room for the bf16 KV cache",
            131_072 => "Tokens. For coding tools, in sessions that are not too long",
            160_000 => "Tokens. Just enough for long Claude Code sessions",
            200_000 => "Tokens. Needs a compressed KV cache",
            262_000 => "Tokens. The most ninfer takes; best with the nvfp4 KV cache",
            262_144 => "Tokens. Enough for long sessions; memory is only used as it fills",
            524_288 => "Tokens",
            NATIVE_CONTEXT => "Tokens. The most there is; Basalt then uses the smallest KV cache",
            _ => "Tokens, as set in config.toml",
        }
    }
}

/// How the conversation's memory is stored on the card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kv {
    Nvfp4,
    Int8,
    Fp16,
    K8v4,
    Fp8,
    Bf16,
    /// llama.cpp's.
    F16,
    Q8,
    Q4,
    /// Left to Basalt, for models this app knows nothing about, and to Strata.
    Auto,
}

impl Kv {
    /// Its size as a part of an uncompressed one.
    pub fn share(self) -> f64 {
        match self {
            Self::Nvfp4 | Self::Q4 => 0.28,
            Self::K8v4 => 0.4,
            Self::Int8 | Self::Fp8 => 0.52,
            Self::Q8 => 0.53,
            Self::Fp16 | Self::Bf16 | Self::F16 | Self::Auto => 1.,
        }
    }
}

impl Choice for Kv {
    fn options(engine: Engine) -> &'static [Self] {
        match engine {
            Engine::Basalt => &[Self::Nvfp4, Self::Int8, Self::Fp16, Self::K8v4],
            Engine::LlamaCpp => &[Self::Q8, Self::F16, Self::Q4],
            Engine::Relic => &[Self::Q4, Self::K8v4, Self::Int8, Self::Fp16],
            Engine::Strata => &[Self::Auto],
            _ => &[Self::K8v4, Self::Nvfp4, Self::Fp8, Self::Int8, Self::Bf16],
        }
    }

    fn offered(engine: Engine, traits: &Traits) -> Vec<Self> {
        match engine {
            Engine::Basalt | Engine::LlamaCpp => traits.kvs().to_vec(),
            _ => Self::options(engine).to_vec(),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Nvfp4 => "nvfp4",
            Self::Int8 => "int8",
            Self::Fp16 => "fp16",
            Self::K8v4 => "k8v4",
            Self::Fp8 => "fp8",
            Self::Bf16 => "bf16",
            Self::F16 => "f16",
            Self::Q8 => "q8_0",
            Self::Q4 => "q4_0",
            Self::Auto => "Automatic",
        }
    }

    fn about(self, engine: Engine) -> &'static str {
        match (self, engine) {
            (Self::Nvfp4, Engine::Basalt) => {
                "Smallest, and fastest in long conversations; tiny quality cost"
            }
            (Self::Nvfp4, _) => "Smallest; may repeat itself in very long agent sessions",
            (Self::Int8, Engine::Basalt) => {
                "Basalt's quality pick; slower when two long conversations run"
            }
            (Self::Int8, _) => "8-bit integers; larger",
            (Self::Fp16, _) => "The most exact, and the largest",
            (Self::K8v4, Engine::Basalt) => "Accepted, but not measured",
            (Self::K8v4, _) => "More exact than nvfp4 for a little more memory",
            (Self::Fp8, Engine::Basalt) => "8-bit floats; as good as the model needs",
            (Self::Fp8, _) => "8-bit floats for keys and values",
            (Self::F16, _) => "The most exact, and the largest",
            (Self::Q8, _) => "Half the memory for a tiny quality cost",
            (Self::Q4, Engine::Relic) => "Smallest, and what the engine was measured with",
            (Self::Q4, _) => "Smallest; long conversations can get worse",
            (Self::Auto, Engine::Strata) => "Strata picks it by the model and the card",
            (Self::Auto, _) => "Basalt picks it",
            (Self::Bf16, _) => "Uncompressed; above 150,000 tokens nvfp4 is used instead",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Vision {
    /// On; Basalt then takes memory for it only while it reads an image.
    Dynamic,
    Off,
}

impl Choice for Vision {
    fn options(engine: Engine) -> &'static [Self] {
        match engine {
            Engine::Relic => &[Self::Off],
            _ => &[Self::Dynamic, Self::Off],
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Dynamic => "Images and video",
            Self::Off => "Text only",
        }
    }

    fn about(self, engine: Engine) -> &'static str {
        match (self, engine) {
            (Self::Dynamic, Engine::Strata) => "Takes 1 to 2 GB of memory all the time",
            (Self::Dynamic, Engine::Basalt) => "Uses video memory only while it reads an image",
            (_, Engine::Other) => "What apps are told; the server has its own setting",
            (Self::Dynamic, _) => "Takes about 1 GB of video memory all the time",
            (Self::Off, _) => "Requests with images are refused",
        }
    }
}

/// Guessing tokens ahead. Greedy output is the same either way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Drafter {
    Dflash2,
    Mtp,
    Off,
    /// A model in a file of its own, for llama.cpp.
    File,
    /// The one that Basalt or Strata uses for the model.
    Own,
}

impl Choice for Drafter {
    fn options(engine: Engine) -> &'static [Self] {
        match engine {
            Engine::Basalt => &[Self::Dflash2, Self::Mtp, Self::Off],
            Engine::LlamaCpp => &[Self::File, Self::Off, Self::Mtp],
            Engine::Relic => &[Self::Dflash2, Self::Off],
            Engine::Strata => &[Self::Own, Self::Off],
            _ => &[Self::Mtp, Self::Dflash2],
        }
    }

    fn offered(engine: Engine, traits: &Traits) -> Vec<Self> {
        match engine {
            Engine::Basalt | Engine::LlamaCpp => traits.drafters(),
            _ => Self::options(engine).to_vec(),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Dflash2 => "DFlash 2",
            Self::Mtp => "MTP",
            Self::Off => "Off",
            Self::File => "Draft model",
            Self::Own => "The model's own",
        }
    }

    fn about(self, engine: Engine) -> &'static str {
        match (self, engine) {
            (Self::Own, Engine::Strata) => "Faster; the drafter that Strata has for this model",
            (Self::Own, _) => "Faster; the drafter that Basalt has for this model",
            (Self::Dflash2, Engine::Basalt) => "Fastest, most of all on code, JSON and tool calls",
            (Self::Dflash2, Engine::Relic) => {
                "Much faster; takes the DFlash 2 file from the Models page"
            }
            (Self::Dflash2, _) => "Faster when much of the prompt is cached",
            (Self::Mtp, Engine::Basalt) => "Faster than no drafting, slower than DFlash 2",
            (Self::File, _) => "Fastest; the draft model that is here takes some video memory",
            (Self::Mtp, Engine::LlamaCpp) => "Guesses tokens ahead with layers of the model",
            (Self::Mtp, _) => "Works with every model",
            (Self::Off, Engine::LlamaCpp) => "One token at a time",
            (Self::Off, _) => "One token at a time; the slowest",
        }
    }
}

/// Where Basalt reads the n-gram table from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NgramTable {
    Direct,
    Ram,
}

impl Choice for NgramTable {
    fn options(_: Engine) -> &'static [Self] {
        &[Self::Direct, Self::Ram]
    }

    fn label(self) -> &'static str {
        match self {
            Self::Direct => "From the SSD",
            Self::Ram => "In RAM",
        }
    }

    fn about(self, _: Engine) -> &'static str {
        match self {
            Self::Direct => "Takes no RAM",
            Self::Ram => {
                "Reads faster, but keeps all of it in RAM: 10.7 GiB for Qwen4 35B, far more for larger models"
            }
        }
    }
}

/// Seconds without requests before Basalt unloads the model; 0 keeps it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct IdleUnload(pub u32);

impl Choice for IdleUnload {
    fn options(_: Engine) -> &'static [Self] {
        &[Self(0), Self(300), Self(900), Self(1800), Self(3600)]
    }

    fn label(self) -> &'static str {
        match self.0 {
            0 => "Never",
            300 => "After 5 minutes",
            900 => "After 15 minutes",
            1800 => "After 30 minutes",
            3600 => "After 1 hour",
            _ => "Custom",
        }
    }

    fn about(self, _: Engine) -> &'static str {
        match self.0 {
            0 => "The model stays in video memory until the server stops",
            _ => "Frees the memory; the next request waits while it loads again",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preset {
    pub name: String,
    pub engine: Engine,
    /// The model's file name in the engine's models folder.
    pub model: String,
    pub context: ContextSize,
    pub kv: Kv,
    pub vision: Vision,
    pub drafter: Drafter,
    pub ngram_table: NgramTable,
    /// 0 leaves it to Basalt.
    pub ram_cap_gib: u32,
    pub idle_unload_secs: IdleUnload,
    pub parallel: u32,
    /// Added to the engine's command as they are.
    pub extra_options: String,
    /// A name of its own to be served as, beside the other presets. Without one
    /// it has the name they share, of which one runs at a time.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub own_id: String,
    /// Where the server is, for [`Engine::Other`].
    #[serde(skip_serializing_if = "String::is_empty")]
    pub server: String,
    /// A chat template to use for the model's own; see `advice::template`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    /// A LoRA adapter for the model: a file name in llama.cpp's models folder.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub lora: String,
    /// How the next token is picked if an app does not say.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sampling: Option<Sampling>,
    /// What the last speed test found. Last, as a table has to be in TOML.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed: Option<Speed>,
    /// What the last test for coding found.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skills: Option<Skills>,
}

/// Measured best with Basalt on an RTX 5090 with 64 GB of RAM.
impl Default for Preset {
    fn default() -> Self {
        Self {
            name: "New preset".into(),
            engine: Engine::Basalt,
            model: String::new(),
            context: ContextSize(262_144),
            kv: Kv::Nvfp4,
            vision: Vision::Dynamic,
            drafter: Drafter::Dflash2,
            ngram_table: NgramTable::Direct,
            ram_cap_gib: 10,
            idle_unload_secs: IdleUnload(0),
            parallel: 2,
            extra_options: String::new(),
            own_id: String::new(),
            server: String::new(),
            template: None,
            lora: String::new(),
            sampling: None,
            speed: None,
            skills: None,
        }
    }
}

impl Preset {
    /// The same preset for another model. Another engine has other choices, so
    /// its settings then start from that engine's defaults.
    pub fn with_model(self, engine: Engine, model: String) -> Self {
        if engine == self.engine {
            let is_same = model == self.model;
            return Self {
                model,
                // These were for the other model.
                template: self.template.filter(|_| is_same),
                lora: if is_same { self.lora } else { String::new() },
                sampling: self.sampling.filter(|_| is_same),
                ..self
            };
        }
        let fresh = Self {
            name: self.name,
            parallel: self.parallel,
            own_id: self.own_id,
            engine,
            model,
            ..Self::default()
        };
        match engine {
            Engine::Basalt => return fresh,
            Engine::LlamaCpp => {
                return Self {
                    context: ContextSize(32_768),
                    kv: Kv::Q8,
                    drafter: Drafter::Off,
                    ..fresh
                };
            }
            Engine::Relic => {
                return Self {
                    context: ContextSize(131_072),
                    kv: Kv::Q4,
                    vision: Vision::Off,
                    ..fresh
                };
            }
            Engine::Strata => {
                return Self {
                    context: ContextSize(131_072),
                    kv: Kv::Auto,
                    drafter: Drafter::Own,
                    ..fresh
                };
            }
            Engine::Other => {
                return Self {
                    context: ContextSize(32_768),
                    vision: Vision::Off,
                    drafter: Drafter::Off,
                    ..fresh
                };
            }
            Engine::Ninfer | Engine::NinferAll => {}
        }
        Self {
            context: ContextSize(160_000),
            kv: Kv::K8v4,
            vision: Vision::Off,
            drafter: Drafter::Mtp,
            ..fresh
        }
    }

    /// The same for presets with the same settings, whatever their names.
    pub fn settings_id(&self) -> String {
        let bare = Self {
            name: String::new(),
            own_id: String::new(),
            speed: None,
            skills: None,
            ..self.clone()
        };
        let text = serde_json::to_string(&bare).unwrap_or_default();
        let sum = Sha256::digest(text.as_bytes());
        sum.iter().take(6).map(|b| format!("{b:02x}")).collect()
    }

    /// Its main settings in a few words.
    pub fn summary(&self) -> String {
        let vision = if self.has_vision() {
            "images"
        } else {
            "text only"
        };
        if self.engine == Engine::Other {
            return [self.context.label(), vision, &self.place()].join(" · ");
        }
        if self.engine == Engine::Strata {
            // It decides the rest.
            let off = (self.drafter == Drafter::Off).then_some("no drafting");
            let parts: Vec<_> = [Some(self.context.label()), off, Some(vision)]
                .into_iter()
                .flatten()
                .collect();
            return parts.join(" · ");
        }
        let mut parts = vec![self.context.label(), self.effective_kv().label()];
        // NInfer-all picks its own drafting.
        if self.engine != Engine::NinferAll {
            parts.push(self.effective_drafter().label());
        }
        parts.push(vision);
        parts.join(" · ")
    }

    /// The computer and port of its server, without the rest of the address.
    pub fn place(&self) -> String {
        match remote::parse(&self.server) {
            Ok((host, port)) => format!("{host}:{port}"),
            Err(_) => "no address".into(),
        }
    }

    /// The KV format used: a 1M context keeps every expert on the card only
    /// with nvfp4, and bf16 does not fit beside a long one.
    pub fn effective_kv(&self) -> Kv {
        let too_large = self.kv == Kv::Bf16 && self.context.0 > BF16_CONTEXT;
        let is_small = matches!(self.kv, Kv::Fp8 | Kv::Auto);
        let is_forced = self.engine != Engine::LlamaCpp && self.context.0 >= NATIVE_CONTEXT;
        if is_forced && !is_small || too_large {
            Kv::Nvfp4
        } else {
            self.kv
        }
    }

    /// The drafter used: DFlash 2 needs weights that not every model has.
    pub fn effective_drafter(&self) -> Drafter {
        if self.engine == Engine::Ninfer && !packs::has_dflash2(&self.model) {
            Drafter::Mtp
        } else {
            self.drafter
        }
    }

    pub fn has_vision(&self) -> bool {
        self.vision == Vision::Dynamic
            && self.engine != Engine::Relic
            && packs::can_see(&self.model)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strata_decides_what_a_preset_does_not_say() {
        let file = "strata-glimmer-q8_0.json";
        let preset = Preset::default().with_model(Engine::Strata, file.into());
        assert_eq!(preset.summary(), "131,072 · images");
        assert!(preset.has_vision());
        assert_eq!(
            ContextSize::options(Engine::Strata).last(),
            Some(&ContextSize(524_288))
        );
        let plain = Preset {
            drafter: Drafter::Off,
            vision: Vision::Off,
            ..preset
        };
        assert_eq!(plain.summary(), "131,072 · no drafting · text only");
    }

    #[test]
    fn another_engine_brings_its_own_defaults() {
        let basalt = Preset {
            name: "Mine".into(),
            parallel: 4,
            ram_cap_gib: 6,
            ..Preset::default()
        };
        let ninfer = basalt.clone().with_model(Engine::Ninfer, "m.ninfer".into());
        assert_eq!((ninfer.name.as_str(), ninfer.parallel), ("Mine", 4));
        assert!(Kv::options(Engine::Ninfer).contains(&ninfer.kv));
        assert!(ContextSize::options(Engine::Ninfer).contains(&ninfer.context));
        assert!(Drafter::options(Engine::Ninfer).contains(&ninfer.drafter));

        let same = basalt.clone().with_model(Engine::Basalt, "b.basalt".into());
        assert_eq!(same.ram_cap_gib, 6);
    }

    #[test]
    fn bf16_gives_way_to_a_long_context() {
        let preset = |context| Preset {
            engine: Engine::Ninfer,
            kv: Kv::Bf16,
            context: ContextSize(context),
            ..Preset::default()
        };
        assert_eq!(preset(100_000).effective_kv(), Kv::Bf16);
        assert_eq!(preset(160_000).effective_kv(), Kv::Nvfp4);
    }
}
