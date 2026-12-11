use o3crust::control_map::ControlMapper;
use o3crust::history::{AbSlot, EditOrigin, ParamHistory};
use o3crust::params::ParamStore;
use o3crust::presets::{Preset, PresetBank};

/// Owns the plugin's preset bank, undo/redo + A/B history, and external control map.
///
/// All operations run off the audio thread.
pub struct EqState {
    bank: PresetBank,
    history: ParamHistory,
    control: ControlMapper,
}

impl EqState {
    pub fn new(store: &ParamStore) -> Self {
        Self {
            bank: PresetBank::new("o3EQpro"),
            history: ParamHistory::new(store),
            control: ControlMapper::new(),
        }
    }

    pub fn capture_preset(&mut self, name: &str, folder: &str, store: &ParamStore) -> usize {
        let preset = Preset::capture(name, folder, store);
        self.bank.add_preset(preset)
    }

    pub fn apply_preset(&mut self, index: usize, store: &ParamStore) -> bool {
        let Some(preset) = self.bank.preset(index) else {
            return false;
        };
        preset.apply(store).is_ok()
    }

    /// Program change with modulo wrap-around across the bank.
    pub fn load_select(&mut self, program: usize, store: &ParamStore) -> bool {
        if self.bank.is_empty() {
            return false;
        }
        let wrapped = program % self.bank.len();
        self.bank.select_program(wrapped, store).is_ok()
    }

    /// Commits the current `store` state as a user edit in undo history.
    ///
    /// Note: `ParamHistory::record_edit` compares `store` against the previously recorded
    /// active-slot snapshot, so callers invoke `snapshot` after mutating `store`.
    pub fn snapshot(&mut self, store: &ParamStore) -> bool {
        self.history.record_edit(store, EditOrigin::User)
    }

    pub fn undo(&mut self, store: &ParamStore) -> bool {
        self.history.undo(store).unwrap_or(false)
    }

    pub fn redo(&mut self, store: &ParamStore) -> bool {
        self.history.redo(store).unwrap_or(false)
    }

    pub fn toggle_ab(&mut self, store: &ParamStore) -> Option<AbSlot> {
        self.history.toggle_ab(store).ok()
    }

    #[inline]
    pub fn bank(&self) -> &PresetBank {
        &self.bank
    }

    #[inline]
    pub fn bank_mut(&mut self) -> &mut PresetBank {
        &mut self.bank
    }

    #[inline]
    pub fn history(&self) -> &ParamHistory {
        &self.history
    }

    #[inline]
    pub fn history_mut(&mut self) -> &mut ParamHistory {
        &mut self.history
    }

    #[inline]
    pub fn control(&self) -> &ControlMapper {
        &self.control
    }

    #[inline]
    pub fn control_mut(&mut self) -> &mut ControlMapper {
        &mut self.control
    }
}
