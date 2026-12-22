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
}

impl Engine {
    pub const ALL: [Self; 3] = [Self::Basalt, Self::Ninfer, Self::NinferAll];

    pub fn name(self) -> &'static str {
        match self {
            Self::Basalt => "Basalt",
            Self::Ninfer => "ninfer",
            Self::NinferAll => "NInfer-all",
        }
    }

    pub fn is_ninfer(self) -> bool {
        self != Self::Basalt
    }

    /// The extension of its model files.
    pub fn extension(self) -> &'static str {
        if self.is_ninfer() { "ninfer" } else { "basalt" }
    }

    /// Its subfolder in the one folder for all models.
    pub fn folder(self) -> &'static str {
        match self {
            Self::Basalt => "basalt",
            Self::Ninfer => "ninfer",
            Self::NinferAll => "ninfer-all",
        }
    }

    /// How often Ctrl+C must be pressed: NInfer-all asks for a second one.
    pub fn interrupts(self) -> u32 {
        if self == Self::NinferAll { 2 } else { 1 }
    }
}
