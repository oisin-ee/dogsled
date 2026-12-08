use crate::Dogsled;
use crux_core::{
    Core,
    bridge::{Bridge, EffectId},
};

/// The byte-oriented interface used by every shell.
pub struct CoreFfi {
    core: Bridge<Dogsled>,
}

impl std::fmt::Debug for CoreFfi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CoreFfi").finish_non_exhaustive()
    }
}

impl Default for CoreFfi {
    fn default() -> Self {
        Self::new()
    }
}

#[boltffi::export]
impl CoreFfi {
    #[must_use]
    pub fn new() -> Self {
        crate::logging::init();
        Self {
            core: Bridge::new(Core::new()),
        }
    }

    /// Send a serialized event and return serialized effects.
    /// # Errors
    /// Returns the bridge error if the event cannot be decoded.
    pub fn update(&self, data: &[u8]) -> Result<Vec<u8>, String> {
        let mut effects = Vec::new();
        self.core
            .update(data, &mut effects)
            .map(|()| effects)
            .map_err(|e| e.to_string())
    }

    /// Resolve an effect and return serialized effects.
    /// # Errors
    /// Returns the bridge error for an invalid effect id or response.
    pub fn resolve(&self, id: u32, data: &[u8]) -> Result<Vec<u8>, String> {
        let mut effects = Vec::new();
        self.core
            .resolve(EffectId(id), data, &mut effects)
            .map(|()| effects)
            .map_err(|e| e.to_string())
    }

    /// Return the serialized view model.
    /// # Errors
    /// Returns the bridge error if the view cannot be serialized.
    pub fn view(&self) -> Result<Vec<u8>, String> {
        let mut view = Vec::new();
        self.core
            .view(&mut view)
            .map(|()| view)
            .map_err(|e| e.to_string())
    }
}
