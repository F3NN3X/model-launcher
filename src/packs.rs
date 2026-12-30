//! The model files in the engines' models folders.

use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::{engine::Engine, family, strata, transfer::UNFINISHED};

/// A model this app knows more about than its file name says.
struct Known {
    file: &'static str,
    name: &'static str,
    about: &'static str,
    /// Carries the weights the DFlash 2 drafter needs.
    dflash2: bool,
    vision: bool,
}

const fn known_model(file: &'static str, name: &'static str, about: &'static str) -> Known {
    Known {
        file,
        name,
        about,
        dflash2: true,
        vision: true,
    }
}

const fn mtp_only(model: Known) -> Known {
    Known {
        dflash2: false,
        ..model
    }
}

const KNOWN: &[Known] = &[
    known_model(
        "Shockem-Qwen4-35B-A3B-Abliterated-NVFP4.basalt",
        "Qwen4 35B A3B Abliterated · Shockem",
        "Heretic 2, 3/100 refusals, KL 0.048",
    ),
    known_model(
        "SC117-Qwen4-35B-A3B-abliterated-NVFP4.basalt",
        "Qwen4 35B A3B Abliterated · SC117",
        "The most downloaded abliterated pack",
    ),
    known_model(
        "qwen3_8_27b_nvfp4.ninfer",
        "Qwen3.8 27B NVFP4",
        "The official model",
    ),
    mtp_only(known_model(
        "swift_qwen3_8_27b_nvfp4.ninfer",
        "Swift Qwen3.8 27B NVFP4",
        "Community graft",
    )),
    known_model(
        "qwen3_8_27b_swift_abliterated_nvfp4.ninfer",
        "Swift Qwen3.8 27B Abliterated",
        "Community, uncensored",
    ),
    known_model(
        "swift_1_5_qwen3_8_27b_orcarouter_nvfp4.ninfer",
        "Swift 1.5 Qwen3.8 27B OrcaRouter",
        "Community, uncensored; tested up to 32k tokens",
    ),
    known_model(
        "qwen3_8_27b.ninfer",
        "Qwen3.8 27B",
        "Uses less video memory",
    ),
    mtp_only(known_model(
        "qwen3_6_27b_nvfp4.ninfer",
        "Qwen3.6 27B NVFP4",
        "The official model",
    )),
    mtp_only(known_model(
        "qwen3_6_27b.ninfer",
        "Qwen3.6 27B",
        "Uses less video memory",
    )),
    Known {
        vision: false,
        ..mtp_only(known_model(
            "qwen3_6_35b_a3b.ninfer",
            "Qwen3.6 35B A3B",
            "Mixture of experts",
        ))
    },
    known_model(
        QWEN4_HC8,
        "Qwen4 35B A3B NVFP4 Abliterated",
        "Mixture of experts, uncensored",
    ),
];

const QWEN4_HC8: &str = "Qwen4-35B-A3B-NVFP4-Abliterated-HC8-ninfer-v3.ninfer";
/// What the files of n-gram tables have in their names. They go with a model
/// and are not one themselves.
const TABLE_MARKS: [&str; 2] = ["ngram", "engram"];

/// What the image readers of llama.cpp's models have in theirs.
const PROJECTOR: &str = "mmproj";
/// In the name of the first file of a `.gguf` model in several.
const FIRST: &str = "-00001-of-";
/// What the small models that guess ahead for another `.gguf` one have in
/// their names, and how the names of those start that hold its MTP layers.
const DRAFTS: [&str; 5] = ["dflash2", "dflash", "dspark", "eagle3", "lilicorr"];
const MTP: &str = "mtp-";

/// The files the user's scripts gave another name: repository, file, name here.
const RENAMED: &[(&str, &str, &str)] = &[
    (
        "Shockem/Qwen4-35B-A3B-Abliterated-NVFP4-Basalt",
        "Qwen4-35B-A3B-Abliterated-NVFP4.basalt",
        "Shockem-Qwen4-35B-A3B-Abliterated-NVFP4.basalt",
    ),
    (
        "SC117/Qwen4-35B-A3B-abliterated-Basalt",
        "Qwen4-35B-A3B-abliterated-NVFP4.basalt",
        "SC117-Qwen4-35B-A3B-abliterated-NVFP4.basalt",
    ),
    (
        "KyokoTanaami/Universal-Qwen4-35B-A3B-DFlash2",
        "stage1_bf16.pack",
        "Qwen4-35B-A3B-DFlash2.pack",
    ),
    (
        "knoopx/Swift-Qwen3.8-27B-NInfer",
        "Swift-Qwen3.8-27b-nvfp4-w8g32-q4g64-q5g64-q6g64-bf16.v3.ninfer",
        "swift_qwen3_8_27b_nvfp4.ninfer",
    ),
    (
        "kvnxiao/swift-1.5-qwen3.8-27b-orcarouter-dflash2-nvfp4-ninfer",
        "swift-1.5-qwen3.8-27b-orcarouter-dflash2-nvfp4.ninfer",
        "swift_1_5_qwen3_8_27b_orcarouter_nvfp4.ninfer",
    ),
];

fn known(file: &str) -> Option<&'static Known> {
    KNOWN.iter().find(|k| k.file.eq_ignore_ascii_case(file))
}

fn stem(file: &str) -> &str {
    Path::new(file)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(file)
}

pub fn name(file: &str) -> &str {
    let own = || match part(file) {
        Some(_) => &file[..file.rfind(FIRST).unwrap_or(file.len())],
        None if strata::is_model(file) => &stem(file)["strata-".len()..],
        None => stem(file),
    };
    known(file).map_or_else(own, |k| k.name)
}

pub fn about(file: &str) -> Option<&'static str> {
    known(file).map(|k| k.about)
}

/// Unknown models get the benefit of the doubt; the engine says if it cannot.
pub fn has_dflash2(file: &str) -> bool {
    known(file).is_none_or(|k| k.dflash2)
}

pub fn can_see(file: &str) -> bool {
    known(file).is_none_or(|k| k.vision)
}

/// Whether the file, given with or without its folder, is one `engine` uses.
pub fn is_for(engine: Engine, path: &str) -> bool {
    match engine {
        Engine::Relic => return is_for_relic(path),
        Engine::Strata => return strata::is_model(file_name(path)),
        _ => {}
    }
    Path::new(path)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case(engine.extension()))
        && (engine != Engine::LlamaCpp || !is_helper(path))
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// strata-relic runs one model, in many versions, and takes its n-gram table and
/// draft model from files with extensions of their own.
fn is_for_relic(path: &str) -> bool {
    let file = file_name(path);
    let lower = file.to_lowercase();
    let is_its = plain_name(&lower).contains("qwen4-35b-a3b");
    match lower.rsplit_once('.') {
        Some((_, "gguf")) => is_its && !is_helper(file) && !is_projector(file) && !is_draft(file),
        Some((_, "gguf_file")) => is_its && table_mark(&lower).is_some(),
        Some((_, "pack")) => is_draft(file) && is_its || RENAMED.iter().any(|r| r.1 == file),
        _ => false,
    }
}

/// Where strata-relic keeps its own copy of the model at `path`, which it makes
/// at the first start; see `relic.py`.
pub fn prepared(path: &Path) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default();
    path.with_file_name("prepared").join(stem)
}

/// The size of that copy; 0 without one.
pub fn prepared_bytes(path: &Path) -> u64 {
    let copy = prepared(path).join("trunk40.gguf");
    copy.metadata().map_or(0, |meta| meta.len())
}

/// Whether the `.gguf` file only helped to make others, or is a later part of a
/// model in several files, of which the engine is given the first.
fn is_helper(path: &str) -> bool {
    let file = path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
        .to_lowercase();
    file.starts_with("imatrix") || part(&file).is_some_and(|(n, _)| n > 1)
}

/// Which part the file is of a model in how many, such as "…-00002-of-00003.gguf".
fn part(file: &str) -> Option<(u32, u32)> {
    let (name, extension) = file.rsplit_once('.')?;
    let (before, count) = name.rsplit_once("-of-")?;
    let (_, number) = before.rsplit_once('-')?;
    let is_number = |text: &str| text.len() == 5 && text.bytes().all(|b| b.is_ascii_digit());
    (extension.eq_ignore_ascii_case("gguf") && is_number(count) && is_number(number))
        .then(|| Some((number.parse().ok()?, count.parse().ok()?)))?
}

/// The names of the files that belong to the first one of a model in several.
/// The engine finds them by these, so they cannot be chosen.
pub fn later_parts(first: &str) -> Vec<String> {
    let (Some((1, count)), Some(at)) = (part(first), first.rfind(FIRST)) else {
        return Vec::new();
    };
    let (before, after) = (&first[..at], &first[at + FIRST.len()..]);
    (2..=count)
        .map(|n| format!("{before}-{n:05}-of-{after}"))
        .collect()
}

/// The model file at `path`, and its later parts if it has any, with whether
/// each is there.
fn all_parts(path: &Path) -> impl Iterator<Item = (PathBuf, bool)> {
    let file = path.file_name().and_then(|file| file.to_str());
    let later = later_parts(file.unwrap_or_default());
    std::iter::once(path.to_path_buf())
        .chain(later.into_iter().map(|part| path.with_file_name(part)))
        .map(|path| {
            let is_there = path.is_file();
            (path, is_there)
        })
}

/// The files that make up the model at `path`, of those that are there.
pub fn files_of(path: &Path) -> Vec<PathBuf> {
    all_parts(path)
        .filter_map(|(path, is_there)| is_there.then_some(path))
        .collect()
}

/// A file that the model at `path` needs and is not there.
pub fn missing_part(path: &Path) -> Option<PathBuf> {
    all_parts(path).find_map(|(path, is_there)| (!is_there).then_some(path))
}

/// Their size together.
pub fn size_of(path: &Path) -> u64 {
    let sizes = files_of(path).into_iter().filter_map(|p| p.metadata().ok());
    sizes.map(|meta| meta.len()).sum()
}

/// The image reader of a `.gguf` model.
pub fn is_projector(file: &str) -> bool {
    file.to_lowercase().contains(PROJECTOR)
}

/// Whether it is a small model that guesses ahead for another.
pub fn is_draft(file: &str) -> bool {
    let file = file.to_lowercase();
    let is_named = file.starts_with(MTP) || DRAFTS.iter().any(|mark| file.contains(mark));
    // Those of strata-relic have an extension of their own.
    file.ends_with(".pack") || is_named && file.ends_with(".gguf")
}

/// Whether it holds the MTP layers of another, which llama.cpp has to be told.
pub fn is_mtp(file: &str) -> bool {
    is_draft(file) && file.to_lowercase().starts_with(MTP)
}

/// The model that an image reader is for, as far as its name says: without
/// the number format, such as "-F16", and with one kind of dash.
fn projector_of(file: &str) -> String {
    let name = plain_name(stem(file));
    let (before, after) = name.split_once(PROJECTOR).unwrap_or(("", &name));
    let before = before.trim_matches('-');
    if !before.is_empty() {
        return before.into();
    }
    without_format(after)
}

/// The model that a draft model is for, in the same way.
fn drafted_by(file: &str) -> String {
    let mut name = plain_name(stem(file));
    for mark in DRAFTS {
        name = name.replace(mark, "");
    }
    without_format(name.strip_prefix(MTP).unwrap_or(&name))
}

fn without_format(name: &str) -> String {
    const FORMATS: [&str; 16] = [
        "f16", "bf16", "f32", "q8", "q6", "q5", "q4", "int4", "int8", "nvfp4", "0", "1", "k", "m",
        "s", "xl",
    ];
    let mut words: Vec<&str> = name.split('-').filter(|word| !word.is_empty()).collect();
    while words.last().is_some_and(|word| FORMATS.contains(word)) {
        words.pop();
    }
    words.join("-")
}

fn plain_name(name: &str) -> String {
    name.to_lowercase().replace(['_', '.', ' '], "-")
}

/// Where in the lowercase file name an n-gram table says that it is one.
fn table_mark(lower: &str) -> Option<usize> {
    TABLE_MARKS.iter().filter_map(|mark| lower.find(mark)).min()
}

/// Whether it only goes with a model: an n-gram table, an image reader or a
/// draft model.
pub fn is_table(file: &str) -> bool {
    table_mark(&file.to_lowercase()).is_some() || is_projector(file) || is_draft(file)
}

/// Whether NInfer-all or strata-relic refuses the model without an n-gram table
/// in another file. ninfer and Basalt have it in the model's own.
pub fn needs_table(engine: Engine, file: &str) -> bool {
    engine == Engine::Relic
        || engine == Engine::NinferAll && file.to_lowercase().starts_with("qwen4")
}

/// Whether `table`, which only goes with a model, is for `file`: what comes before
/// the mark in its name is the start of the model's.
pub fn table_fits(table: &str, file: &str) -> bool {
    if is_projector(table) {
        let of = projector_of(table);
        return !of.is_empty() && plain_name(file).starts_with(&of);
    }
    if is_draft(table) {
        let of = drafted_by(table);
        return !of.is_empty() && plain_name(file).starts_with(&of);
    }
    let table = table.to_lowercase();
    let Some(mark) = table_mark(&table) else {
        return false;
    };
    let family = table[..mark].trim_end_matches(['-', '_', '.']);
    !family.is_empty() && file.to_lowercase().starts_with(family)
}

/// The name a file of the Hugging Face repository `repo` gets here. `None` for
/// one that could end up outside the models folder.
pub fn local_name(repo: &str, path: &str) -> Option<String> {
    let file = path.rsplit('/').next().unwrap_or(path);
    let renamed = RENAMED
        .iter()
        .find(|(from, theirs, _)| from.eq_ignore_ascii_case(repo) && *theirs == file);
    if let Some((.., name)) = renamed {
        return Some((*name).into());
    }
    let is_plain = !file.starts_with('.')
        && !file.contains(|c: char| c.is_control() || r#"<>:"\|?*"#.contains(c));
    // Many are called the same, which does not tell what model they are for.
    if is_projector(file) && projector_of(file).is_empty() {
        let model = repo.rsplit('/').next().unwrap_or(repo);
        let model = model.trim_end_matches("-GGUF").trim_end_matches("-gguf");
        let rest = file[PROJECTOR.len().min(file.len())..].trim_start_matches(['-', '_', '.']);
        return is_plain.then(|| format!("{PROJECTOR}-{model}-{rest}"));
    }
    is_plain.then(|| file.into())
}

/// The file Basalt keeps a pack's token totals in, beside the pack.
pub fn totals_file(file: &str) -> String {
    let stem = stem(file);
    let key = match stem.split('-').next() {
        // the names basalt-serve.ps1 gave them, so their totals carry on.
        Some(short @ ("Shockem" | "SC117")) if known(file).is_some() => short.to_lowercase(),
        _ => stem.into(),
    };
    format!("totals-{key}.json")
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pack {
    pub engine: Engine,
    pub dir: PathBuf,
    pub file: String,
    /// Of all its parts, if it is in several.
    pub bytes: u64,
    /// A LoRA adapter, which the file itself says.
    pub is_adapter: bool,
}

impl Pack {
    pub fn path(&self) -> PathBuf {
        self.dir.join(&self.file)
    }

    /// An n-gram table, image reader, draft model or adapter, which cannot run
    /// by itself.
    pub fn is_table(&self) -> bool {
        is_table(&self.file) || self.is_adapter
    }
}

/// Whether `dir` has files of the engine, or downloads to carry on with.
pub fn in_use(engine: Engine, dir: &Path) -> bool {
    dir.join(UNFINISHED).is_dir() || !scan(engine, dir).is_empty()
}

/// The engine's files directly in `dir`, by name. Unfinished downloads live in
/// subfolders, so those are not looked into.
pub fn scan(engine: Engine, dir: &Path) -> Vec<Pack> {
    let mut packs: Vec<Pack> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let file = entry.file_name().into_string().ok()?;
            if !is_for(engine, &file) {
                return None;
            }
            let path = entry.path();
            path.is_file().then(|| Pack {
                engine,
                dir: dir.into(),
                file,
                bytes: match engine {
                    Engine::Strata => strata::size_of(&path),
                    _ => size_of(&path),
                },
                is_adapter: engine == Engine::LlamaCpp
                    && family::traits(&path).is_some_and(|traits| traits.is_adapter()),
            })
        })
        .collect();
    packs.sort_by_key(|p| name(&p.file).to_lowercase());
    packs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn totals_keep_the_names_they_had() {
        let shockem = "Shockem-Qwen4-35B-A3B-Abliterated-NVFP4.basalt";
        assert_eq!(totals_file(shockem), "totals-shockem.json");
        assert_eq!(totals_file("Some-Model.basalt"), "totals-Some-Model.json");
    }

    #[test]
    fn an_unknown_model_is_named_after_its_file() {
        assert_eq!(name("Some-Model.basalt"), "Some-Model");
        assert!(has_dflash2("x.ninfer") && can_see("x.ninfer"));
        assert!(!has_dflash2("swift_qwen3_8_27b_nvfp4.ninfer"));
        assert!(!can_see("qwen3_6_35b_a3b.ninfer"));
    }

    #[test]
    fn tables_are_told_from_models_and_go_with_their_family() {
        let hc8 = "Qwen4-35B-A3B-NVFP4-Abliterated-HC8-ninfer-v3.ninfer";
        let tables = [
            "Qwen4-35B-A3B-ngram-table-BF16-ninfer-v3.ninfer",
            "qwen4-35b-a3b.ngram-q8.ninfer",
            "Qwen4-Engram-IQ4_NL.ninfer",
        ];
        assert!(tables.iter().all(|table| table_fits(table, hc8)));
        let other = "DeepSeek-V4.1-Flash-1214-Engram-IQ4_NL-ninfer-v3.ninfer";
        assert!(!table_fits(other, hc8) && !table_fits(hc8, hc8));
        assert!(table_fits(other, "DeepSeek-V4.1-Flash-1214-GSQ-RCO.ninfer"));
        assert!(!table_fits("ngram-table.ninfer", hc8));
        assert!(needs_table(Engine::NinferAll, hc8) && !needs_table(Engine::Ninfer, hc8));
    }

    #[test]
    fn an_image_reader_goes_with_its_model() {
        let model = "Qwen3VL-4B-Instruct-Q8_0.gguf";
        assert!(table_fits("mmproj-Qwen3VL-4B-Instruct-F16.gguf", model));
        assert!(table_fits("Qwen3VL-4B-Instruct.mmproj-Q8_0.gguf", model));
        assert!(!table_fits("mmproj-Qwen3VL-8B-Instruct-F16.gguf", model));
        assert!(!table_fits("mmproj-F16.gguf", model));
        // Which is why such a one is saved under another name.
        let name = local_name("unsloth/Qwen3.8-27B-GGUF", "mmproj-BF16.gguf").unwrap();
        assert_eq!(name, "mmproj-Qwen3.8-27B-BF16.gguf");
        assert!(table_fits(&name, "Qwen3.8-27B-UD-Q4_K_XL.gguf"));
    }

    #[test]
    fn a_draft_model_goes_with_its_model() {
        let model = "Qwen3.8-27B-UD-Q4_K_XL.gguf";
        for draft in [
            "mtp-Qwen3.8-27B-Q4_0.gguf",
            "dflash-Qwen3.8-27B-Q4_K_M.gguf",
            "Qwen3.8-27B-DFlash2-BF16.gguf",
        ] {
            assert!(is_table(draft) && table_fits(draft, model), "{draft}");
        }
        assert!(!table_fits("dflash-Qwen3.8-9B-Q8_0.gguf", model));
        // It has the layers inside, and is a whole model.
        assert!(!is_draft("Qwen3.8-27B-MTP-Q4_K_M.gguf") && !is_draft("m-dflash2.basalt"));
        assert!(is_mtp("mtp-Qwen3.8-27B-Q4_0.gguf") && !is_mtp("dflash-Qwen3.8-27B-Q8_0.gguf"));
    }

    #[test]
    fn only_whole_gguf_models_are_listed() {
        let is = |path| is_for(Engine::LlamaCpp, path);
        assert!(is("a/M-Q4_K_M.gguf") && is("M-00001-of-00003.gguf") && is("mmproj-F16.gguf"));
        assert!(!is("M-00002-of-00003.gguf") && !is("imatrix_unsloth.gguf") && !is("M.basalt"));
        assert_eq!(part("Model-1-of-a-kind.gguf"), None);
        assert_eq!(part("M-00001-of-00003.basalt"), None);
    }

    #[test]
    fn strata_relic_takes_its_three_kinds_of_file() {
        let is = |path| is_for(Engine::Relic, path);
        let model = "Qwen4-35B-A3B-GSQ-RCO-IQ3_XXS-00001-of-00002.gguf";
        let table = "engram/Qwen4-35B-A3B-engram-Q5_1.gguf_file";
        assert!(is(model) && is(table) && is("strata/stage1_bf16.pack"));
        assert!(!is("Qwen3.8-27B-Q4_K_M.gguf") && !is("strata/stage2_dreal_bf16.pack"));
        assert!(!is("mmproj-Qwen4-35B-A3B-BF16.gguf") && !is("mtp-Qwen4-35B-A3B-Q8_0.gguf"));
        assert!(!is("Qwen4-35B-A3B-UD-Q4_K_XL-00002-of-00002.gguf"));

        let repo = "KyokoTanaami/Universal-Qwen4-35B-A3B-DFlash2";
        let draft = local_name(repo, "strata/stage1_bf16.pack").unwrap();
        assert!(is(&draft) && is_draft(&draft) && table_fits(&draft, model));
        let table = local_name("unsloth/Qwen4-35B-A3B-GGUF", table).unwrap();
        assert!(is_table(&table) && !is_draft(&table) && table_fits(&table, model));
        assert!(needs_table(Engine::Relic, model) && !is_table(model));
    }

    #[test]
    fn a_model_in_parts_is_one() {
        let dir = tempfile::tempdir().unwrap();
        let first = "M-Q8-00001-of-00003.gguf";
        assert_eq!(name(first), "M-Q8");
        assert_eq!(
            later_parts(first),
            ["M-Q8-00002-of-00003.gguf", "M-Q8-00003-of-00003.gguf"]
        );
        assert!(later_parts("M-Q8-00002-of-00003.gguf").is_empty());
        fs::write(dir.path().join(first), "123").unwrap();
        fs::write(dir.path().join("M-Q8-00002-of-00003.gguf"), "45").unwrap();
        let found = scan(Engine::LlamaCpp, dir.path());
        assert_eq!((found.len(), found[0].bytes), (1, 5));
        let missing = missing_part(&found[0].path()).unwrap();
        assert!(missing.ends_with("M-Q8-00003-of-00003.gguf"));
    }

    #[test]
    fn a_download_gets_the_name_known_here_and_no_unsafe_one() {
        let name = |path| local_name("knoopx/Swift-Qwen3.8-27B-NInfer", path);
        let swift = "Swift-Qwen3.8-27b-nvfp4-w8g32-q4g64-q5g64-q6g64-bf16.v3.ninfer";
        assert_eq!(name(swift).unwrap(), "swift_qwen3_8_27b_nvfp4.ninfer");
        assert_eq!(name("sub/x.ninfer").unwrap(), "x.ninfer");
        for bad in [r"..\x.ninfer", "c:x.ninfer", "sub/.ninfer", "a\nb.ninfer"] {
            assert_eq!(name(bad), None, "{bad}");
        }
    }

    #[test]
    fn scan_finds_only_the_engines_models_in_the_folder_itself() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("b.basalt"), "12345").unwrap();
        fs::write(dir.path().join("A.BASALT"), "").unwrap();
        fs::write(dir.path().join("n.ninfer"), "").unwrap();
        fs::create_dir(dir.path().join("_dl")).unwrap();
        fs::write(dir.path().join("_dl/partial.basalt"), "").unwrap();

        let files = |engine| -> Vec<_> {
            scan(engine, dir.path())
                .into_iter()
                .map(|p| (p.file, p.bytes))
                .collect()
        };
        assert_eq!(
            files(Engine::Basalt),
            [("A.BASALT".into(), 0), ("b.basalt".into(), 5)]
        );
        assert_eq!(files(Engine::Ninfer), [("n.ninfer".into(), 0)]);
        assert!(scan(Engine::Basalt, Path::new("Z:/no/such/folder")).is_empty());
    }
}
