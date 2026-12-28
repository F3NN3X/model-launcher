//! Memory in use, on the card and in the computer.

use std::time::Duration;

use gpui_kit::{AppContext as _, Context, SharedString, Task};
use nvml_wrapper::Nvml;

use crate::{fit::Pc, system};

const POLL: Duration = Duration::from_secs(2);
/// Basalt ends requests when less than 1 GiB is left, so warn well before.
const LOW_RAM_GIB: f64 = 3.;
const ENOUGH_RAM_GIB: f64 = 5.;
const GIB: f64 = (1u64 << 30) as f64;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Memory {
    /// Used and total on the first card, in GiB; `None` without NVIDIA's driver.
    pub vram: Option<(f64, f64)>,
    pub free_ram: Option<f64>,
    /// What models can count on; `None` without an NVIDIA card.
    pub pc: Option<Pc>,
}

impl Memory {
    fn read(nvml: Option<&Nvml>) -> Self {
        let vram = nvml
            .and_then(|nvml| nvml.device_by_index(0).ok()?.memory_info().ok())
            .map(|m| (tenths(m.used as f64 / GIB), tenths(m.total as f64 / GIB)));
        Self {
            vram,
            free_ram: system::free_ram_gib().map(tenths),
            pc: nvml.and_then(read_pc),
        }
    }

    pub fn is_low(&self) -> bool {
        self.free_ram.is_some_and(|free| free < LOW_RAM_GIB)
    }
}

fn read_pc(nvml: &Nvml) -> Option<Pc> {
    let card = nvml.device_by_index(0).ok()?;
    let compute = card.cuda_compute_capability().ok()?;
    Some(Pc {
        compute: (compute.major, compute.minor),
        vram: card.memory_info().ok()?.total,
        ram: system::total_ram_bytes()?,
    })
}

/// Without the maker's part of it, which every card has.
fn card_name(nvml: &Nvml) -> Option<SharedString> {
    let name = nvml.device_by_index(0).ok()?.name().ok()?;
    let short = name.trim_start_matches("NVIDIA ");
    Some(short.trim_start_matches("GeForce ").to_string().into())
}

/// Rounded as it is shown, so the window is only drawn again for a change.
fn tenths(value: f64) -> f64 {
    (value * 10.).round() / 10.
}

pub struct Monitor {
    memory: Memory,
    /// The name of the first card, such as "RTX 5090".
    card: Option<SharedString>,
    /// Whether it has looked at the card at all.
    ready: bool,
    _poll: Task<()>,
}

impl Monitor {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let poll = cx.spawn(async move |this, cx| {
            // Loading NVIDIA's library takes a moment.
            let (mut nvml, card) = cx
                .background_spawn(async {
                    let nvml = Nvml::init().ok();
                    let card = nvml.as_ref().and_then(card_name);
                    (nvml, card)
                })
                .await;
            let _ = this.update(cx, |this, _| this.card = card);
            loop {
                let (memory, back) = cx
                    .background_spawn(async move { (Memory::read(nvml.as_ref()), nvml) })
                    .await;
                nvml = back;
                let updated = this.update(cx, |this, cx| {
                    if !this.ready || this.memory != memory {
                        this.ready = true;
                        this.memory = memory;
                        cx.notify();
                    }
                });
                if updated.is_err() {
                    return;
                }
                cx.background_executor().timer(POLL).await;
            }
        });
        Self {
            memory: Memory::default(),
            card: None,
            ready: false,
            _poll: poll,
        }
    }

    pub fn is_ready(&self) -> bool {
        self.ready
    }

    pub fn card(&self) -> Option<&SharedString> {
        self.card.as_ref()
    }

    pub fn memory(&self) -> Memory {
        self.memory
    }
}

/// Says once that RAM runs low, and again only after it has recovered.
#[derive(Default)]
pub struct LowRamAlarm {
    rung: bool,
}

impl LowRamAlarm {
    /// Whether to warn now.
    pub fn check(&mut self, memory: Memory) -> bool {
        let Some(free) = memory.free_ram else {
            return false;
        };
        if free > ENOUGH_RAM_GIB {
            self.rung = false;
        }
        let ring = memory.is_low() && !self.rung;
        self.rung |= ring;
        ring
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn low_ram_is_told_once_until_it_recovers() {
        let mut alarm = LowRamAlarm::default();
        let mut check = |free| {
            alarm.check(Memory {
                free_ram: Some(free),
                ..Memory::default()
            })
        };
        let told: Vec<_> = [12., 2.5, 2., 4., 2.5, 6., 2.9].map(&mut check).into();
        assert_eq!(told, [false, true, false, false, false, false, true]);
    }
}
