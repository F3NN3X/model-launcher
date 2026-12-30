//! The inference servers this app can run.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Engine {
    #[default]
    Basalt,
    /// ninfer-windows, for `.ninfer` models.
    Ninfer,
    /// The NInfer-all fork, which also runs Qwen4.
    NinferAll,
    /// llama.cpp's server, for `.gguf` models.
    LlamaCpp,
    /// strata-relic, for Qwen4 35B as a `.gguf` model.
    Relic,
    /// Strata, for the models that it offers itself; see `strata`.
    Strata,
    /// A server that this app does not run; see `remote`.
    Other,
}

impl Engine {
    /// Those that the app can install and start.
    pub const ALL: [Self; 6] = [
        Self::Basalt,
        Self::Ninfer,
        Self::NinferAll,
        Self::LlamaCpp,
        Self::Relic,
        Self::Strata,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Basalt => "Basalt",
            Self::Ninfer => "ninfer",
            Self::NinferAll => "NInfer-all",
            Self::LlamaCpp => "llama.cpp",
            Self::Relic => "strata-relic",
            Self::Strata => "Strata",
            Self::Other => "Other server",
        }
    }

    pub fn is_ninfer(self) -> bool {
        matches!(self, Self::Ninfer | Self::NinferAll)
    }

    /// The extension of its model files.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Basalt => "basalt",
            Self::Ninfer | Self::NinferAll => "ninfer",
            Self::LlamaCpp | Self::Relic => "gguf",
            // The settings of a model, which name its files.
            Self::Strata => "json",
            Self::Other => "",
        }
    }

    /// Its subfolder in the one folder for all models.
    pub fn folder(self) -> &'static str {
        match self {
            Self::Basalt => "basalt",
            Self::Ninfer => "ninfer",
            Self::NinferAll => "ninfer-all",
            Self::LlamaCpp => "llama.cpp",
            Self::Relic => "strata-relic",
            Self::Strata => "strata",
            Self::Other => "other",
        }
    }

    /// How often Ctrl+C must be pressed: NInfer-all asks for a second one.
    pub fn interrupts(self) -> u32 {
        if self == Self::NinferAll { 2 } else { 1 }
    }
}
