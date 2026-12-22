//! What Basalt's and llama.cpp's models accept and run best with. Each kind of
//! model takes other settings, and Basalt refuses to start with one that its
//! model does not know. The kind is read from the start of the model file.

use std::{
    collections::HashMap,
    fs::File,
    io::{Read as _, Seek as _, SeekFrom},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
    time::{Duration, SystemTime},
};

use crate::{
    engine::Engine,
    fit::Pc,
    gguf,
    preset::{Choice as _, ContextSize, Drafter, Kv, NATIVE_CONTEXT, Preset, Vision},
};

const GIB: u64 = 1 << 30;
/// Long enough for coding tools, and more is seldom filled.
const USUAL_CONTEXT: u32 = 262_144;
/// What the engine takes beside the weights and the conversation, and what
/// Windows and other apps do.
const BESIDE: u64 = 3 * GIB;
/// The same for a mixture of experts, with its fixed parts and conversation.
const BESIDE_EXPERTS: u64 = 9 * GIB;
/// Enough RAM to read long prompts fast, when the card holds every expert.
const USUAL_RAM_GIB: u32 = 10;
/// The first bytes of the metadata; the long lists come after what is read here.
const META_HEAD: u64 = 256 << 10;

/// From the guides that come with Basalt 0.10.
struct Family {
    arch: &'static str,
    /// The KV caches it takes, the best one first.
    kv: &'static [Kv],
    /// Bytes per token of those, for models that have to be on the card.
    kv_bytes: &'static [(Kv, u64)],
    /// Has an n-gram table.
    table: bool,
    /// Can be told which of its drafters to use.
    names_drafter: bool,
    /// Answers one request at a time.
    one_slot: bool,
}

const fn family(arch: &'static str, kv: &'static [Kv]) -> Family {
    Family {
        arch,
        kv,
        kv_bytes: &[],
        table: false,
        names_drafter: false,
        one_slot: false,
    }
}

const FAMILIES: &[Family] = &[
    Family {
        table: true,
        names_drafter: true,
        ..family("qwen4exp", &[Kv::Nvfp4, Kv::Int8, Kv::Fp16, Kv::K8v4])
    },
    Family {
        table: true,
        ..family("deepseek41", &[Kv::Fp8, Kv::Fp16])
    },
    Family {
        table: true,
        ..family("hy4flash", &[Kv::Fp8, Kv::Fp16])
    },
    Family {
        kv_bytes: &[(Kv::Int8, 33_792), (Kv::Nvfp4, 20_480), (Kv::Fp16, 65_536)],
        ..family("qwen35", &[Kv::Int8, Kv::Nvfp4, Kv::Fp16])
    },
    Family {
        kv_bytes: &[(Kv::Int8, 10_547), (Kv::Nvfp4, 5_900), (Kv::Fp16, 20_480)],
        ..family(ALL_ON_CARD, &[Kv::Int8, Kv::Nvfp4, Kv::Fp16])
    },
    family("inkling2", &[Kv::Fp8, Kv::Int8, Kv::Nvfp4, Kv::Fp16]),
    Family {
        one_slot: true,
        ..family("ernie55", &[Kv::Fp8, Kv::Fp16])
    },
    Family {
        // of the 31B; the smaller ones take less.
        kv_bytes: &[(Kv::Fp8, 44_000), (Kv::Fp16, 88_000)],
        ..family("gemma4", &[Kv::Fp8, Kv::Fp16])
    },
    Family {
        one_slot: true,
        ..family("glm5next", &[])
    },
    family("mistral5", &[Kv::Fp8, Kv::Int8]),
    family(GGUF, &[Kv::Q8, Kv::F16, Kv::Q4]),
    Family {
        kv_bytes: &[
            (Kv::Int8, 7_066),
            (Kv::Nvfp4, 3_789),
            (Kv::Fp8, 6_656),
            (Kv::Fp16, 13_312),
        ],
        ..family("museglimmer", &[Kv::Int8, Kv::Nvfp4, Kv::Fp8, Kv::Fp16])
    },
];

/// Every model of llama.cpp's, as it takes the same settings for all.
const GGUF: &str = "gguf";
/// llama.cpp takes the memory for all of it at the start.
const USUAL_GGUF_CONTEXT: u32 = 131_072;
/// Long enough for chats and short coding sessions, where the video memory is
/// too small or not known.
const MODEST_CONTEXT: u32 = 32_768;

/// The longest text that is made searchable in one piece. Editors send far
/// shorter ones.
const LONGEST_PIECE: u32 = 8_192;

/// The one mixture of experts that cannot keep some of them in RAM.
const ALL_ON_CARD: &str = "qwen35moe";

/// What a model file says about its model.
#[derive(Clone, Debug, PartialEq)]
pub struct Traits {
    arch: String,
    /// The longest context it was made for.
    context: u32,
    vision: bool,
    dflash2: bool,
    mtp: bool,
    dmtp: bool,
    /// A draft model for it is in a file beside it.
    draft: bool,
    /// The kind that a `.gguf` file says it is.
    kind: String,
    /// It turns text into numbers for a search, and does not chat.
    embeds: bool,
    /// A LoRA adapter, which only goes with a model.
    adapter: bool,
    /// Bytes of the experts; 0 for a dense model.
    experts: u64,
    /// Bytes of everything but the image reader, which waits in RAM.
    weights: u64,
    /// Bytes per token of an uncompressed KV cache, where the file tells.
    kv_bytes: u64,
}

/// Qwen4 35B, which the app was made for: for a file that cannot be read.
impl Default for Traits {
    fn default() -> Self {
        Self {
            arch: "qwen4exp".into(),
            context: NATIVE_CONTEXT,
            vision: true,
            dflash2: true,
            mtp: true,
            dmtp: false,
            draft: false,
            kind: String::new(),
            embeds: false,
            adapter: false,
            experts: 18_119_557_120,
            weights: 34_384_266_047,
            kv_bytes: 0,
        }
    }
}

impl Traits {
    fn family(&self) -> Option<&'static Family> {
        FAMILIES.iter().find(|family| family.arch == self.arch)
    }

    /// Whether the same settings suit both.
    pub fn is_kin(&self, other: &Self) -> bool {
        // Two of llama.cpp's can be as different as any.
        self.arch != GGUF && self.arch == other.arch && self.has_experts() == other.has_experts()
    }

    pub fn has_table(&self) -> bool {
        self.family().is_some_and(|family| family.table)
    }

    pub fn has_one_slot(&self) -> bool {
        self.family().is_some_and(|family| family.one_slot)
    }

    pub fn with_vision(self, vision: bool) -> Self {
        Self { vision, ..self }
    }

    pub fn with_draft(self, draft: bool) -> Self {
        Self { draft, ..self }
    }

    fn engine(&self) -> Engine {
        if self.arch == GGUF {
            Engine::LlamaCpp
        } else {
            Engine::Basalt
        }
    }

    pub fn can_see(&self) -> bool {
        self.vision
    }

    /// Whether it only makes text searchable, such as code for an editor.
    pub fn embeds(&self) -> bool {
        self.embeds
    }

    pub fn is_adapter(&self) -> bool {
        self.adapter
    }

    /// Whether the adapter `self` was made for models such as `model`.
    pub fn adapts(&self, model: &Self) -> bool {
        self.adapter && self.kind == model.kind
    }

    pub fn has_experts(&self) -> bool {
        self.experts > 0
    }

    pub fn max_context(&self) -> u32 {
        self.context
    }

    /// The best one first. A kind that is new to this app is left to Basalt.
    pub fn kvs(&self) -> &'static [Kv] {
        match self.family() {
            Some(family) if !family.kv.is_empty() => family.kv,
            _ => &[Kv::Auto],
        }
    }

    /// The best one first.
    pub fn drafters(&self) -> Vec<Drafter> {
        let Some(family) = self.family() else {
            return vec![Drafter::Own];
        };
        if self.arch == GGUF {
            return [
                (self.draft, Drafter::File),
                (true, Drafter::Off),
                (self.mtp, Drafter::Mtp),
            ]
            .into_iter()
            .filter_map(|(has, drafter)| has.then_some(drafter))
            .collect();
        }
        let named = family.names_drafter;
        [
            // Basalt picks DMTP by itself where a model has it.
            (
                !named || self.dmtp || !(self.dflash2 || self.mtp),
                Drafter::Own,
            ),
            (named && self.dflash2, Drafter::Dflash2),
            (named && self.mtp, Drafter::Mtp),
            (true, Drafter::Off),
        ]
        .into_iter()
        .filter_map(|(has, drafter)| has.then_some(drafter))
        .collect()
    }

    /// `preset` as this model takes it, otherwise unchanged.
    pub fn settled(&self, preset: &Preset) -> Preset {
        let mut kv = preset.kv;
        if !self.kvs().contains(&kv) {
            kv = self.kvs()[0];
        }
        // The smallest there is; see `Preset::effective_kv`.
        let is_long = preset.context.0 >= NATIVE_CONTEXT;
        if is_long && !self.kvs().contains(&Kv::Nvfp4) && self.kvs().contains(&Kv::Fp8) {
            kv = Kv::Fp8;
        }
        let drafters = self.drafters();
        Preset {
            context: ContextSize(preset.context.0.min(self.context)),
            kv,
            drafter: if drafters.contains(&preset.drafter) {
                preset.drafter
            } else {
                drafters[0]
            },
            vision: if self.vision {
                preset.vision
            } else {
                Vision::Off
            },
            parallel: if self.has_one_slot() {
                1
            } else {
                preset.parallel
            },
            ..preset.clone()
        }
    }

    /// `preset` as [`settled`](Self::settled), but with the best settings if it
    /// was clearly made for another kind of model.
    pub fn adapted(&self, preset: &Preset, pc: Option<Pc>) -> Preset {
        let suits = self.kvs().contains(&preset.kv) && self.drafters().contains(&preset.drafter);
        if suits {
            self.settled(preset)
        } else {
            self.best(preset, pc)
        }
    }

    /// `preset` with what suits this model and PC best. Its name, and what is a
    /// matter of taste, stay.
    pub fn best(&self, preset: &Preset, pc: Option<Pc>) -> Preset {
        let (context, kv) = self.best_memory(pc);
        // Else as much RAM as the experts need that the card has no room for.
        let on_card =
            pc.is_none_or(|pc| self.experts + BESIDE_EXPERTS <= pc.vram) && self.has_experts();
        self.settled(&Preset {
            context,
            kv,
            drafter: self.drafters()[0],
            vision: Vision::Dynamic,
            ngram_table: Preset::default().ngram_table,
            ram_cap_gib: if on_card { USUAL_RAM_GIB } else { 0 },
            ..preset.clone()
        })
    }

    /// The longest usual context, and the best KV cache that fits with it.
    fn best_memory(&self, pc: Option<Pc>) -> (ContextSize, Kv) {
        let best = self.kvs()[0];
        if self.embeds {
            return (ContextSize(self.context.min(LONGEST_PIECE)), best);
        }
        if self.arch == GGUF {
            return (self.gguf_context(best, pc), best);
        }
        let longest = ContextSize(USUAL_CONTEXT.min(self.context));
        let kv_bytes = self.family().map_or(&[][..], |family| family.kv_bytes);
        let must_fit = !self.has_experts() || self.arch == ALL_ON_CARD;
        let Some(pc) = pc.filter(|_| must_fit && !kv_bytes.is_empty()) else {
            return (longest, best);
        };
        let room = pc.vram.saturating_sub(self.weights + BESIDE);
        let mut contexts = ContextSize::offered(self.engine(), self);
        contexts.retain(|context| *context <= longest);
        contexts.reverse();
        let fits = |context: ContextSize, kv: Kv| {
            let per_token = kv_bytes.iter().find(|(of, _)| *of == kv);
            per_token.is_some_and(|(_, bytes)| u64::from(context.0) * bytes <= room)
        };
        let shortest = contexts.last().copied().unwrap_or(longest);
        contexts
            .into_iter()
            .flat_map(|context| [best, Kv::Nvfp4].map(|kv| (context, kv)))
            .find(|(context, kv)| fits(*context, *kv))
            .unwrap_or((shortest, best))
    }
}

impl Traits {
    /// The longest usual context that the card has room for beside the model.
    /// llama.cpp starts with any, but runs more of the model from RAM then.
    fn gguf_context(&self, kv: Kv, pc: Option<Pc>) -> ContextSize {
        let room = pc.map_or(0, |pc| pc.vram.saturating_sub(self.weights + BESIDE));
        let per_token = (self.kv_bytes as f64 * kv.share()) as u64;
        let fits = |context: &ContextSize| {
            context.0 <= MODEST_CONTEXT
                || context.0 <= USUAL_GGUF_CONTEXT
                    && per_token > 0
                    && u64::from(context.0) * per_token <= room
        };
        let sizes = ContextSize::offered(Engine::LlamaCpp, self);
        let best = sizes.into_iter().rfind(fits);
        best.unwrap_or(ContextSize(self.context))
    }

    /// The video memory that `preset` takes with all of it on the card, where the
    /// engine would run the rest from RAM.
    pub fn whole(&self, preset: &Preset) -> u64 {
        let per_token = self.kv_bytes as f64 * preset.kv.share();
        self.weights + BESIDE + (f64::from(preset.context.0) * per_token) as u64
    }
}

/// What the model file at `path` says; `None` if it says nothing known.
pub fn traits(path: &Path) -> Option<Traits> {
    /// The time of a change is only exact to this on some drives.
    const SETTLED: Duration = Duration::from_secs(2);
    type Seen = HashMap<PathBuf, (u64, Option<SystemTime>, Option<Traits>)>;
    static SEEN: Mutex<Option<Seen>> = Mutex::new(None);

    let meta = path.metadata().ok()?;
    let (len, changed) = (meta.len(), meta.modified().ok());
    let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    let seen = seen.get_or_insert_default();
    if let Some((was_len, was_changed, traits)) = seen.get(path)
        && (*was_len, *was_changed) == (len, changed)
    {
        return traits.clone();
    }
    let traits = read(path, len);
    // Another change right after this one could leave the same time.
    let age = changed.and_then(|at| at.elapsed().ok());
    if age.is_none_or(|age| age >= SETTLED) {
        seen.insert(path.into(), (len, changed, traits.clone()));
    }
    traits
}

/// The file starts with a list of its sections: 64 bytes about the file, then
/// 128 for each section, with its name, place and size.
fn read(path: &Path, len: u64) -> Option<Traits> {
    const START: usize = 64;
    const ENTRY: usize = 128;
    let mut file = File::open(path).ok()?;
    let mut head = Vec::new();
    file.by_ref().take(64 << 10).read_to_end(&mut head).ok()?;
    if head.starts_with(gguf::MAGIC) {
        return read_gguf(path, len);
    }
    if !head.starts_with(b"BASALTMF") {
        return None;
    }
    let count = u32::from_le_bytes(head.get(12..16)?.try_into().ok()?) as usize;
    let number = |entry: &[u8], at: usize| {
        let bytes = entry[at..at + 8].try_into().unwrap_or_default();
        u64::from_le_bytes(bytes)
    };
    let sections: Vec<(String, u64, u64)> = head
        .get(START..)?
        .as_chunks::<ENTRY>()
        .0
        .iter()
        .take(count)
        .map(|entry| {
            let name = entry[..64].split(|b| *b == 0).next().unwrap_or_default();
            let name = String::from_utf8_lossy(name).into_owned();
            (name, number(entry, 64), number(entry, 72))
        })
        .collect();
    let size_of = |start: &str| -> u64 {
        let of_it = sections.iter().filter(|(name, ..)| name.starts_with(start));
        of_it.map(|(.., bytes)| bytes).sum()
    };

    let (_, at, bytes) = sections.iter().find(|(name, ..)| name == "meta")?;
    file.seek(SeekFrom::Start(*at)).ok()?;
    let mut meta = Vec::new();
    file.take(META_HEAD.min(*bytes))
        .read_to_end(&mut meta)
        .ok()?;
    let meta = String::from_utf8_lossy(&meta);
    let arch = value(&meta, "general.architecture")?.trim_matches('"');
    let context = value(&meta, &format!("{arch}.context_length")).and_then(|n| n.parse().ok());
    let sees_itself = value(&meta, &format!("{arch}.vision.block_count")).is_some();
    let vision = size_of("vision/");
    Some(Traits {
        context: context.unwrap_or(USUAL_CONTEXT),
        vision: vision > 0 || sees_itself,
        dflash2: size_of("dflash2") > 0,
        mtp: size_of("mtp/") > 0,
        dmtp: size_of("dmtp") > 0,
        draft: false,
        kind: String::new(),
        embeds: false,
        adapter: false,
        experts: sections
            .iter()
            .find(|(name, ..)| name == "experts")
            .map_or(0, |(.., bytes)| *bytes),
        weights: len.saturating_sub(vision),
        kv_bytes: 0,
        arch: arch.into(),
    })
}

fn read_gguf(path: &Path, len: u64) -> Option<Traits> {
    let facts = gguf::read(path)?;
    Some(Traits {
        arch: GGUF.into(),
        context: facts.context.unwrap_or(USUAL_CONTEXT),
        vision: false,
        dflash2: false,
        mtp: facts.has_mtp,
        dmtp: false,
        draft: false,
        kind: facts.arch,
        embeds: facts.embeds,
        adapter: facts.is_adapter,
        experts: if facts.has_experts { len } else { 0 },
        weights: len,
        kv_bytes: facts.kv_bytes,
    })
}

/// The text or number that `key` has in the JSON `text`, of which the end may
/// be missing.
fn value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let key = format!("\"{key}\"");
    let rest = text[text.find(&key)? + key.len()..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let end = rest.find([',', '}'])?;
    Some(rest[..end].trim())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    const RTX_5090: Pc = Pc {
        compute: (12, 0),
        vram: 32_607 << 20,
        ram: 65_206 << 20,
    };

    fn model(arch: &str, experts: u64, weights: u64) -> Traits {
        Traits {
            arch: arch.into(),
            experts: experts * GIB,
            weights: weights * GIB,
            dflash2: false,
            mtp: false,
            ..Traits::default()
        }
    }

    fn mistral() -> Traits {
        model("mistral5", 46, 55)
    }

    /// A small file laid out as Basalt's are.
    fn write(path: &Path, sections: &[(&str, &[u8])]) {
        let mut head = vec![0; 64 << 10];
        head[..8].copy_from_slice(b"BASALTMF");
        head[12..16].copy_from_slice(&(sections.len() as u32).to_le_bytes());
        let mut body = Vec::new();
        for (ix, (name, bytes)) in sections.iter().enumerate() {
            let entry = &mut head[64 + ix * 128..][..128];
            entry[..name.len()].copy_from_slice(name.as_bytes());
            entry[64..72].copy_from_slice(&((64 << 10) + body.len() as u64).to_le_bytes());
            entry[72..80].copy_from_slice(&(bytes.len() as u64).to_le_bytes());
            body.extend_from_slice(bytes);
        }
        head.extend(body);
        fs::write(path, head).unwrap();
    }

    #[test]
    fn a_model_file_tells_what_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("m.basalt");
        let meta = br#"{"gguf_kv":{"general.architecture":"mistral5","mistral5.context_length": 4096,"mistral5.vision.block_count":30,"tokens":["#;
        write(
            &path,
            &[
                ("experts", b"12345"),
                ("experts.layout", b"1"),
                ("meta", meta),
            ],
        );
        let found = traits(&path).unwrap();
        assert_eq!((found.arch.as_str(), found.context), ("mistral5", 4096));
        assert!(found.vision && !found.dflash2 && found.experts == 5);

        // Replaced by another model.
        let meta = br#"{"gguf_kv":{"general.architecture":"qwen4exp"}}"#;
        write(
            &path,
            &[("dflash2", b"1"), ("vision/mmproj", b"123"), ("meta", meta)],
        );
        let found = traits(&path).unwrap();
        assert!(found.vision && found.dflash2 && !found.mtp && !found.has_experts());

        fs::write(&path, "something else").unwrap();
        assert_eq!(traits(&path), None);
        assert_eq!(traits(&dir.path().join("none")), None);
    }

    #[test]
    fn a_preset_made_for_another_model_gets_the_best_settings() {
        let was = Preset {
            name: "Mine".into(),
            extra_options: "--open".into(),
            ..Preset::default()
        };
        let now = mistral().adapted(&was, Some(RTX_5090));
        assert_eq!((now.kv, now.drafter), (Kv::Fp8, Drafter::Own));
        assert_eq!((now.context.0, now.ram_cap_gib), (262_144, 0));
        assert_eq!(
            (&now.name, &now.extra_options),
            (&was.name, &was.extra_options)
        );
        // And is left alone after that.
        let mine = Preset {
            ram_cap_gib: 20,
            kv: Kv::Int8,
            ..now
        };
        assert_eq!(mistral().adapted(&mine, Some(RTX_5090)), mine);
    }

    #[test]
    fn the_defaults_are_the_best_for_qwen4() {
        let preset = Preset::default();
        assert_eq!(Traits::default().best(&preset, Some(RTX_5090)), preset);
        assert_eq!(Traits::default().adapted(&preset, None), preset);
    }

    #[test]
    fn the_longest_context_uses_the_smallest_cache_the_model_takes() {
        let long = Preset {
            context: ContextSize(NATIVE_CONTEXT),
            kv: Kv::Int8,
            ..Preset::default()
        };
        assert_eq!(mistral().settled(&long).effective_kv(), Kv::Fp8);
        assert_eq!(Traits::default().settled(&long).effective_kv(), Kv::Nvfp4);
    }

    #[test]
    fn a_dense_model_gets_a_context_that_fits_the_card() {
        let best = |gib| {
            let best = model("qwen35", 0, gib).best(&Preset::default(), Some(RTX_5090));
            (best.context.0, best.kv)
        };
        assert_eq!(best(20), (262_144, Kv::Int8));
        assert_eq!(best(22), (262_144, Kv::Nvfp4));
        assert_eq!(best(40).0, 32_768);
    }

    #[test]
    fn a_gguf_model_gets_what_llama_cpp_takes_and_the_card_holds() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("m.gguf");
        let numbers = [
            ("block_count", 40),
            ("context_length", 131_072),
            ("attention.head_count_kv", 8),
            ("attention.key_length", 128),
            ("attention.value_length", 128),
        ];
        std::fs::write(&path, gguf::tests::file("llama", &numbers)).unwrap();
        let small = traits(&path).unwrap();
        let was = Preset {
            engine: Engine::LlamaCpp,
            ..Preset::default()
        };
        let best = |traits: &Traits, pc| {
            let best = traits.best(&was, pc);
            assert_eq!((best.kv, best.drafter), (Kv::Q8, Drafter::Off));
            best.context.0
        };
        assert_eq!(best(&small, Some(RTX_5090)), 131_072);
        let short = Preset {
            context: ContextSize(8_192),
            kv: Kv::Q8,
            ..Preset::default()
        };
        let long = Preset {
            context: ContextSize(131_072),
            ..short.clone()
        };
        assert!(small.whole(&short) > small.weights);
        assert!(small.whole(&long) > small.whole(&short) + GIB);
        assert_eq!(best(&small, None), 32_768);
        // 87 kB for each token, and room for 7.8 GiB of them.
        let large = Traits {
            weights: 21 * GIB,
            ..small.clone()
        };
        assert_eq!(best(&large, Some(RTX_5090)), 65_536);
        assert_eq!(small.settled(&was).vision, Vision::Off);
        let sees = small.with_vision(true);
        assert_eq!(sees.settled(&was).vision, Vision::Dynamic);
    }

    #[test]
    fn a_model_for_searches_only_takes_short_texts() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("m.gguf");
        let read = |bytes| {
            fs::write(&path, bytes).unwrap();
            traits(&path).unwrap()
        };
        let context = |length| [("pooling_type", 3), ("context_length", length)];
        let of = |length| {
            let found = read(gguf::tests::file("qwen3", &context(length)));
            assert!(found.embeds());
            found.best(&Preset::default(), None).context.0
        };
        assert_eq!((of(40_960), of(512)), (8_192, 512));
        let chat = read(gguf::tests::file("qwen3", &[("context_length", 9_000)]));
        let adapter = read(gguf::tests::adapter("qwen3"));
        assert!(adapter.adapts(&chat) && !chat.adapts(&chat));
        assert!(!read(gguf::tests::adapter("llama")).adapts(&chat));
    }

    #[test]
    fn a_file_replaced_at_the_same_time_is_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("m.gguf");
        let now = SystemTime::now();
        let context = |length| {
            let bytes = gguf::tests::file("qwen3", &[("context_length", length)]);
            fs::write(&path, bytes).unwrap();
            let file = fs::File::options().write(true).open(&path).unwrap();
            file.set_modified(now).unwrap();
            traits(&path).unwrap().max_context()
        };
        assert_eq!((context(8_192), context(16_384)), (8_192, 16_384));
    }

    #[test]
    fn a_kind_that_is_new_is_left_to_basalt() {
        let new = model("next", 9, 20);
        let best = new.best(&Preset::default(), Some(RTX_5090));
        assert_eq!((best.kv, best.drafter), (Kv::Auto, Drafter::Own));
        assert_eq!(best.effective_kv(), Kv::Auto);
        assert!(!new.has_table());
    }

    #[test]
    fn a_model_without_images_or_slots_is_told_from_one_with() {
        let ernie = Traits {
            vision: false,
            ..model("ernie55", 140, 150)
        };
        let settled = ernie.settled(&Preset::default());
        assert_eq!((settled.vision, settled.parallel), (Vision::Off, 1));
    }
}
