//! Reads what a `.gguf` model says about itself, from the list of names and
//! values at its start.

use std::{collections::HashMap, fs::File, io::Read as _, path::Path};

/// The start of the file. The long lists of tokens come after what is used.
const HEAD: u64 = 1 << 20;
pub const MAGIC: &[u8; 4] = b"GGUF";

#[derive(Clone, Debug, PartialEq)]
pub struct Facts {
    /// The kind of model, such as "qwen35".
    pub arch: String,
    /// It turns text into numbers to search by, and does not chat.
    pub embeds: bool,
    /// It is only a change to a model of its kind, made by training (LoRA).
    pub is_adapter: bool,
    /// The longest context it was made for.
    pub context: Option<u32>,
    /// It can keep some of its weights in RAM without being slow.
    pub has_experts: bool,
    /// It has layers that guess tokens ahead.
    pub has_mtp: bool,
    /// Bytes per token of an uncompressed KV cache. At most: some kinds of
    /// layers take less.
    pub kv_bytes: u64,
}

/// What `path` says; `None` if it is no GGUF file.
pub fn read(path: &Path) -> Option<Facts> {
    let mut head = Vec::new();
    File::open(path)
        .ok()?
        .take(HEAD)
        .read_to_end(&mut head)
        .ok()?;
    let values = Reader(&head).values()?;
    let arch = match values.get("general.architecture")? {
        Value::Text(arch) => arch.as_str(),
        _ => return None,
    };
    let get = |name: &str| values.get(&format!("{arch}.{name}"));
    let number = |name: &str| get(name).and_then(Value::number);

    let layers = number("block_count").unwrap_or(0);
    // Of some models only every so many layers keep the whole conversation.
    let layers = layers / number("full_attention_interval").unwrap_or(1).max(1);
    let heads = number("attention.head_count").unwrap_or(1).max(1);
    let size = number("embedding_length").unwrap_or(0) / heads;
    let per_head = number("attention.key_length").unwrap_or(size)
        + number("attention.value_length").unwrap_or(size);
    let kv_heads = match get("attention.head_count_kv") {
        // One for each layer.
        Some(Value::Numbers(all)) => all.iter().sum(),
        Some(value) => value.number().unwrap_or(heads) * layers,
        None => heads * layers,
    };
    // How the numbers of all tokens become one: 1 to 3. 4 only orders texts.
    let embeds = number("pooling_type").is_some_and(|how| (1..=3).contains(&how));
    let is_adapter = values.get("general.type") == Some(&Value::Text("adapter".into()));
    Some(Facts {
        arch: arch.into(),
        embeds,
        is_adapter,
        context: number("context_length").and_then(|n| n.try_into().ok()),
        has_experts: number("expert_count").is_some_and(|n| n > 0),
        has_mtp: number("nextn_predict_layers").is_some_and(|n| n > 0),
        // Two bytes for each number.
        kv_bytes: kv_heads.saturating_mul(per_head).saturating_mul(2),
    })
}

#[derive(Debug, PartialEq)]
enum Value {
    Number(u64),
    Text(String),
    Numbers(Vec<u64>),
    /// Of a kind that is not used here.
    Other,
}

impl Value {
    fn number(&self) -> Option<u64> {
        match self {
            Self::Number(n) => Some(*n),
            // The largest, for one that differs between layers.
            Self::Numbers(all) => all.iter().copied().max(),
            _ => None,
        }
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    /// Up to the tokens, or to where the text at hand ends.
    fn values(mut self) -> Option<HashMap<String, Value>> {
        if self.take(4)? != MAGIC {
            return None;
        }
        let _version = self.int(4)?;
        let _tensors = self.int(8)?;
        let count = self.int(8)?;
        let mut values = HashMap::new();
        for _ in 0..count {
            let Some(key) = self.text().filter(|key| !key.starts_with("tokenizer.")) else {
                break;
            };
            let Some(value) = self.int(4).and_then(|kind| self.value(kind)) else {
                break;
            };
            values.insert(key, value);
        }
        Some(values)
    }

    fn take(&mut self, count: usize) -> Option<&[u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }

    /// A whole number of `size` bytes, the lowest first.
    fn int(&mut self, size: usize) -> Option<u64> {
        let bytes = self.take(size)?;
        Some(bytes.iter().rev().fold(0, |n, b| n << 8 | u64::from(*b)))
    }

    fn text(&mut self) -> Option<String> {
        let length = self.int(8)?.try_into().ok()?;
        Some(String::from_utf8_lossy(self.take(length)?).into_owned())
    }

    fn value(&mut self, kind: u64) -> Option<Value> {
        const TEXT: u64 = 8;
        const LIST: u64 = 9;
        Some(match kind {
            TEXT => Value::Text(self.text()?),
            LIST => {
                let kind = self.int(4)?;
                let count = self.int(8)?;
                let mut numbers = Vec::new();
                for _ in 0..count {
                    if let Value::Number(n) = self.value(kind)? {
                        numbers.push(n);
                    }
                }
                Value::Numbers(numbers)
            }
            // Fractions, whose bytes only have to be passed.
            6 => self.take(4).map(|_| Value::Other)?,
            12 => self.take(8).map(|_| Value::Other)?,
            0 | 1 | 7 => Value::Number(self.int(1)?),
            2 | 3 => Value::Number(self.int(2)?),
            4 | 5 => Value::Number(self.int(4)?),
            10 | 11 => Value::Number(self.int(8)?),
            _ => return None,
        })
    }
}

#[cfg(test)]
pub mod tests {
    use std::fs;

    use super::*;

    fn text(out: &mut Vec<u8>, text: &str) {
        out.extend((text.len() as u64).to_le_bytes());
        out.extend(text.as_bytes());
    }

    /// The start of a model file with these numbers.
    pub fn file(arch: &str, numbers: &[(&str, u32)]) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        out.extend(3u32.to_le_bytes());
        out.extend(0u64.to_le_bytes());
        out.extend((numbers.len() as u64 + 3).to_le_bytes());
        text(&mut out, "general.architecture");
        out.extend(8u32.to_le_bytes());
        text(&mut out, arch);
        text(&mut out, "general.sampling.temp");
        out.extend(6u32.to_le_bytes());
        out.extend(1f32.to_le_bytes());
        for (name, number) in numbers {
            text(&mut out, &format!("{arch}.{name}"));
            out.extend(4u32.to_le_bytes());
            out.extend(number.to_le_bytes());
        }
        // Cut off in the middle, as a long list is.
        text(&mut out, "tokenizer.ggml.tokens");
        out
    }

    /// The start of a LoRA adapter for models of the kind `arch`.
    pub fn adapter(arch: &str) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        out.extend(3u32.to_le_bytes());
        out.extend(0u64.to_le_bytes());
        out.extend(3u64.to_le_bytes());
        for (key, value) in [
            ("general.architecture", arch),
            ("general.type", "adapter"),
            ("adapter.type", "lora"),
        ] {
            text(&mut out, key);
            out.extend(8u32.to_le_bytes());
            text(&mut out, value);
        }
        out
    }

    #[test]
    fn a_file_says_whether_it_chats() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("m.gguf");
        let facts = |bytes: Vec<u8>| {
            fs::write(&path, bytes).unwrap();
            read(&path).unwrap()
        };
        let chat = facts(file("qwen35", &[("block_count", 1)]));
        assert!(!chat.embeds && !chat.is_adapter && chat.arch == "qwen35");
        assert!(facts(file("bert", &[("pooling_type", 2)])).embeds);
        assert!(!facts(file("bert", &[("pooling_type", 4)])).embeds);
        let lora = facts(adapter("qwen35"));
        assert!(lora.is_adapter && lora.arch == "qwen35");
    }

    #[test]
    fn a_model_says_how_long_its_context_is_and_what_a_token_takes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("m.gguf");
        let numbers = [
            ("block_count", 36),
            ("context_length", 262_144),
            ("embedding_length", 2560),
            ("attention.head_count", 32),
            ("attention.head_count_kv", 8),
            ("attention.key_length", 128),
            ("attention.value_length", 128),
        ];
        fs::write(&path, file("qwen3vl", &numbers)).unwrap();
        let facts = read(&path).unwrap();
        assert_eq!(facts.context, Some(262_144));
        assert!(!facts.has_experts && !facts.has_mtp);
        assert_eq!(facts.kv_bytes, 36 * 8 * 256 * 2);

        let more = [("expert_count", 256), ("nextn_predict_layers", 1)];
        fs::write(&path, file("x", &more)).unwrap();
        let facts = read(&path).unwrap();
        assert!(facts.has_experts && facts.has_mtp && facts.context.is_none());

        fs::write(&path, "GGUF").unwrap();
        assert_eq!(read(&path), None);
        fs::write(&path, "something else").unwrap();
        assert_eq!(read(&path), None);
    }
}
