//! Durable provider facts about relinquished bindings, not executor terminal evidence.
use crate::validation::{error, units};
use crate::{ExecutionRef, TaskBinding, TodoError, TodoList, Unit, UnitRef};
use serde::{Deserialize, Serialize};

/// Why the provider cleared the binding. This does not certify that the worker stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "wasm", derive(tsify::Tsify))]
#[serde(rename_all = "snake_case")]
pub enum ReleaseDisposition {
    Returned,
    Stopped,
    Done,
    Dropped,
}

/// The exact binding released by the provider, retained even after acknowledgement.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "wasm", derive(tsify::Tsify))]
#[serde(deny_unknown_fields)]
pub struct ReleaseMarker {
    pub unit: UnitRef,
    pub execution: ExecutionRef,
    pub binding: TaskBinding,
    pub disposition: ReleaseDisposition,
    pub acknowledged: bool,
}

pub(crate) fn record(unit: &mut Unit, binding: TaskBinding, disposition: ReleaseDisposition) {
    if !unit
        .release_markers
        .iter()
        .any(|marker| marker.binding == binding)
    {
        unit.release_markers.push(ReleaseMarker {
            unit: binding.contract.clone(),
            execution: binding.execution.clone(),
            binding,
            disposition,
            acknowledged: false,
        });
    }
}

/// Returns unacknowledged markers in snapshot order, oldest first within each unit.
#[must_use]
pub fn releasable(state: &TodoList) -> Vec<ReleaseMarker> {
    units(state)
        .into_iter()
        .flat_map(|(unit, _, _)| &unit.release_markers)
        .filter(|marker| !marker.acknowledged)
        .cloned()
        .collect()
}

/// Acknowledges an exact marker. Returns false for a duplicate or an unknown execution.
///
/// # Errors
/// Refuses a binding that does not match the execution or its recorded release.
pub fn acknowledge_release(
    state: &mut TodoList,
    execution: &ExecutionRef,
    binding: &TaskBinding,
) -> Result<bool, TodoError> {
    if &binding.execution != execution {
        return Err(error("BINDING_MISMATCH: release execution differs"));
    }
    let mut known = false;
    let units = state.tasks.iter_mut().flat_map(|task| {
        task.unit.iter_mut().chain(
            task.subtasks
                .iter_mut()
                .filter_map(|child| child.unit.as_mut()),
        )
    });
    for marker in units.flat_map(|unit| &mut unit.release_markers) {
        if &marker.execution == execution {
            known = true;
            if &marker.binding == binding {
                return Ok(!std::mem::replace(&mut marker.acknowledged, true));
            }
        }
    }
    if known {
        return Err(error("BINDING_MISMATCH: recorded release binding differs"));
    }
    Ok(false)
}
