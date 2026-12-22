//! The model files in the engines' models folders.

use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::{engine::Engine, transfer::UNFINISHED};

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
    known(file).map_or_else(|| stem(file), |k| k.name)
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
    Path::new(path)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case(engine.extension()))
}

/// Where in the lowercase file name an n-gram table says that it is one.
fn table_mark(lower: &str) -> Option<usize> {
    TABLE_MARKS.iter().filter_map(|mark| lower.find(mark)).min()
}

pub fn is_table(file: &str) -> bool {
    table_mark(&file.to_lowercase()).is_some()
}

/// Whether NInfer-all refuses the model without an n-gram table in another
/// file. ninfer and Basalt have it in the model's own.
pub fn needs_table(engine: Engine, file: &str) -> bool {
    engine == Engine::NinferAll && file.to_lowercase().starts_with("qwen4")
}

/// Whether the n-gram table `table` is for the model `file`: what comes before
/// the mark in its name is the start of the model's.
pub fn table_fits(table: &str, file: &str) -> bool {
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
    pub bytes: u64,
}

impl Pack {
    pub fn path(&self) -> PathBuf {
        self.dir.join(&self.file)
    }

    /// An n-gram table, which goes with a model and cannot run by itself.
    pub fn is_table(&self) -> bool {
        is_table(&self.file)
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
            let meta = fs::metadata(entry.path()).ok()?;
            meta.is_file().then(|| Pack {
                engine,
                dir: dir.into(),
                file,
                bytes: meta.len(),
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
