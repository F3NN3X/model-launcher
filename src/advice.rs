//! What the makers of a model advise for it, from its pages on Hugging Face: how
//! to pick the next token, and how conversations are written down for it.

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{files, hub};

/// What is not set is left to the engine, or to the app that asks.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sampling {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top_p: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top_k: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_p: Option<f64>,
}

impl Sampling {
    fn read(json: &str) -> Option<Self> {
        let all: Value = serde_json::from_str(json).ok()?;
        Self::from(|key| all[key].as_f64())
    }

    /// The first advice in the text of a page, in a line such as
    /// `temperature=1.0, top_p=0.95`. That is the one for general use.
    fn read_page(text: &str) -> Option<Self> {
        let number = |line: &str, key: &str| {
            let (_, after) = line.split_once(key)?;
            let after = after.trim_start_matches(['`', '"', '*', ' ', '=', ':']);
            let is_part = |c: char| c.is_ascii_digit() || c == '.';
            let end = after.find(|c| !is_part(c)).unwrap_or(after.len());
            after[..end].trim_end_matches('.').parse().ok()
        };
        text.lines()
            .map(str::to_lowercase)
            .filter(|line| line.contains("temperature") && line.contains("top_p"))
            .find_map(|line| Self::from(|key| number(&line, key)))
    }

    fn from(value_of: impl Fn(&str) -> Option<f64>) -> Option<Self> {
        let number =
            |key: &str, most: f64| value_of(key).filter(|value| (0. ..=most).contains(value));
        let found = Self {
            temperature: number("temperature", 5.),
            top_p: number("top_p", 1.),
            top_k: number("top_k", 100_000.).map(f64::trunc),
            min_p: number("min_p", 1.),
        };
        (found != Self::default()).then_some(found)
    }

    /// The names of the values, as llama.cpp's options have them, and the values.
    pub fn values(&self) -> impl Iterator<Item = (&'static str, f64)> {
        [
            ("temp", self.temperature),
            ("top-p", self.top_p),
            ("top-k", self.top_k),
            ("min-p", self.min_p),
        ]
        .into_iter()
        .filter_map(|(name, value)| Some((name, value?)))
    }

    pub fn summary(&self) -> String {
        let values = self.values().map(|(name, value)| match name {
            "temp" => format!("temperature {value}"),
            _ => format!("{name} {value}"),
        });
        values.collect::<Vec<_>>().join(", ")
    }
}

/// The repositories to look in: the one the file is from, then what it was made
/// from.
fn sources(repo: &str) -> Result<Vec<String>> {
    let about: Value = serde_json::from_str(&hub::about(repo)?).context("read the model's page")?;
    let base = &about["cardData"]["base_model"];
    let base = match base {
        Value::Array(all) => all.first().and_then(Value::as_str),
        base => base.as_str(),
    };
    let base = base.filter(|base| *base != repo && hub::is_repo(base));
    Ok(std::iter::once(repo)
        .chain(base)
        .map(str::to_string)
        .collect())
}

/// The first of the `repo`'s sources with a `file` that `read` can use.
fn find<T>(repo: &str, file: &str, read: impl Fn(String) -> Option<T>) -> Result<Option<T>> {
    for source in sources(repo)? {
        if let Some(found) = hub::small_file(&source, file)?.and_then(&read) {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

pub fn sampling(repo: &str) -> Result<Sampling> {
    let found = find(repo, "generation_config.json", |text| Sampling::read(&text))?;
    let found = match found {
        Some(found) => Some(found),
        None => find(repo, "README.md", |text| Sampling::read_page(&text))?,
    };
    match found {
        Some(found) => Ok(found),
        None => bail!("The model's page does not name any"),
    }
}

/// Load the template that the makers have now; the name of the file it is kept
/// in, for [`template_path`].
pub fn template(repo: &str) -> Result<String> {
    let found = find(repo, "chat_template.jinja", |text| {
        (!text.trim().is_empty()).then_some(text)
    })?;
    let Some(text) = found else {
        bail!("The model's page has no template of its own");
    };
    let name = format!("{}.jinja", repo.replace('/', "--"));
    files::write_atomic(&template_path(&name), &text)?;
    Ok(name)
}

/// Where a loaded template is.
///
/// Only the last part of `name` counts, so a presets file can't point elsewhere.
pub fn template_path(name: &str) -> std::path::PathBuf {
    let name = std::path::Path::new(name).file_name().unwrap_or_default();
    files::local()
        .join("ModelLauncher")
        .join("templates")
        .join(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advice_is_read_and_nonsense_left_out() {
        let json = r#"{"do_sample":true,"temperature":1.0,"top_k":20,"top_p":0.95,"min_p":7}"#;
        let found = Sampling::read(json).unwrap();
        assert_eq!(found.summary(), "temperature 1, top-p 0.95, top-k 20");
        assert_eq!(found.values().last(), Some(("top-k", 20.)));
        assert_eq!(Sampling::read(r#"{"eos_token_id":3}"#), None);
        assert_eq!(Sampling::read("<html>"), None);

        let page = "Set the temperature and top_p to taste.\n\
            > - General: `temperature=0.6, top_p=0.95, top_k=20, min_p=0.0, presence_penalty=1.5`\n\
            > - Code: `temperature=0.2, top_p=0.8`";
        let found = Sampling::read_page(page).unwrap();
        assert_eq!(
            found.summary(),
            "temperature 0.6, top-p 0.95, top-k 20, min-p 0"
        );
        let said = Sampling::read_page("Use **temperature**: 1.0 and **top_p**: 0.9.").unwrap();
        assert_eq!(said.summary(), "temperature 1, top-p 0.9");
        assert_eq!(Sampling::read_page("# A model"), None);
    }
}
