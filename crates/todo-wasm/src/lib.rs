//! wasm-bindgen bindings of `todo-core`. Each export maps one tool operation;
//! a rejected operation throws a JavaScript `Error` with the core's message.
//!
//! Values cross the boundary as `tsify::Ts`, so a malformed value from
//! JavaScript fails as an ordinary `Result` inside the function and leaks
//! nothing (tsify README, "Why are the `wasm_abi` attributes deprecated").

use todo_core::{
    Change, MutationContext, ReminderHistory, Request, TodoList, TodoSection, WidgetRow,
};
use tsify::{Ts, Tsify};
use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::{JsError, wasm_bindgen};

/// Replaces the whole list with `items`.
///
/// # Errors
///
/// Throws the core's message for an empty list, an empty task, or a repeat.
#[wasm_bindgen]
pub fn init(items: Vec<String>) -> Result<Ts<TodoList>, JsError> {
    let list = todo_core::init(items)?;
    Ok(list.into_ts()?)
}

/// Validates a stored snapshot. It comes from the session file, so it is typed
/// `unknown` and checked here, by the type that owns its shape.
///
/// # Errors
///
/// Throws when `snapshot` is not a valid todo list.
#[wasm_bindgen]
pub fn parse(
    #[wasm_bindgen(unchecked_param_type = "unknown")] snapshot: JsValue,
) -> Result<Ts<TodoList>, JsError> {
    let list: TodoList = Ts::<TodoList>::new_unchecked(snapshot).to_rust()?;
    todo_core::validate(&list)?;
    Ok(list.into_ts()?)
}

/// Validates one changed task without whole-list dependency checks.
///
/// # Errors
/// Throws for malformed shape, status, content, unit or binding fields.
#[wasm_bindgen(js_name = validateTask)]
pub fn validate_task(
    #[wasm_bindgen(unchecked_param_type = "unknown")] task: JsValue,
) -> Result<Ts<todo_core::Task>, JsError> {
    let task = Ts::<todo_core::Task>::new_unchecked(task).to_rust()?;
    todo_core::validate_task(&task)?;
    Ok(task.into_ts()?)
}

/// Applies one validated operation.
///
/// # Errors
///
/// Throws for malformed input or a rejected operation.
#[wasm_bindgen]
pub fn apply(
    list: &Ts<TodoList>,
    #[wasm_bindgen(unchecked_param_type = "unknown")] request: JsValue,
    context: &Ts<MutationContext>,
) -> Result<Ts<Change>, JsError> {
    let request = Ts::<Request>::new_unchecked(request).to_rust()?;
    Ok(todo_core::apply(list.to_rust()?, request, &context.to_rust()?)?.into_ts()?)
}

/// Reads a complete task contract.
///
/// # Errors
/// Rejects unknown IDs or incomplete contracts.
#[wasm_bindgen]
pub fn inspect(list: &Ts<TodoList>, id: &str) -> Result<Ts<todo_core::UnitContract>, JsError> {
    Ok(todo_core::inspect(&list.to_rust()?, id)?.into_ts()?)
}

/// Reads validated current-session activation.
///
/// # Errors
/// Rejects invalid persisted state.
#[wasm_bindgen]
pub fn active(
    list: &Ts<TodoList>,
    session_id: &str,
) -> Result<Option<Ts<todo_core::ActiveUnit>>, JsError> {
    todo_core::active(&list.to_rust()?, session_id)?
        .map(|value| value.into_ts().map_err(JsError::from))
        .transpose()
}

/// Next local unit that can start on this branch.
///
/// # Errors
/// Rejects invalid branch snapshots.
#[wasm_bindgen]
pub fn ready_self(list: &Ts<TodoList>) -> Result<Option<String>, JsError> {
    Ok(todo_core::ready_self(&list.to_rust()?)?.map(str::to_owned))
}

/// Validates and atomically freezes a worker contract.
///
/// # Errors
/// Rejects malformed requests, stale origins and competing claims.
#[wasm_bindgen]
pub fn claim(
    list: &Ts<TodoList>,
    input: &str,
    session_id: &str,
) -> Result<Ts<todo_core::ClaimChange>, JsError> {
    let input = todo_core::parse_claim(input)?;
    Ok(todo_core::claim(list.to_rust()?, &input, session_id)?.into_ts()?)
}

/// Advances an attempted worker revision after its binding has settled.
///
/// # Errors
/// Rejects invalid branch state, foreign sessions, or units that cannot renew.
#[wasm_bindgen]
pub fn renew(
    list: &Ts<TodoList>,
    id: &str,
    session_id: &str,
    attempted: u32,
) -> Result<Ts<Change>, JsError> {
    Ok(todo_core::renew(list.to_rust()?, id, session_id, attempted)?.into_ts()?)
}

/// Imports one validated seed into a fresh worker session.
///
/// # Errors
/// Rejects invalid seed, repository identity or existing work.
#[wasm_bindgen]
pub fn import_unit(
    list: &Ts<TodoList>,
    input: &str,
    session_id: &str,
    repository_id: &str,
) -> Result<Ts<Change>, JsError> {
    let seed = todo_core::parse_seed(input)?;
    Ok(todo_core::import_unit(list.to_rust()?, seed, session_id, repository_id)?.into_ts()?)
}

/// Reads immutable import acknowledgement and closure evidence.
///
/// # Errors
/// Rejects invalid persisted state.
#[wasm_bindgen]
pub fn imported(
    list: &Ts<TodoList>,
    session_id: &str,
) -> Result<Option<Ts<todo_core::ImportReceipt>>, JsError> {
    todo_core::imported(&list.to_rust()?, session_id)?
        .map(|value| value.into_ts().map_err(JsError::from))
        .transpose()
}

/// Records an executor's exact release evidence, never acceptance.
///
/// # Errors
/// Rejects malformed or mismatched settlements.
#[wasm_bindgen]
pub fn settle(
    list: &Ts<TodoList>,
    input: &str,
    session_id: &str,
) -> Result<Ts<todo_core::SettlementChange>, JsError> {
    let input = todo_core::parse_settlement(input)?;
    Ok(todo_core::settle(list.to_rust()?, &input, session_id)?.into_ts()?)
}

/// Lists unacknowledged provider release markers in snapshot order.
///
/// # Errors
/// Rejects malformed snapshots.
#[wasm_bindgen]
pub fn releasable(list: &Ts<TodoList>) -> Result<Vec<Ts<todo_core::ReleaseMarker>>, JsError> {
    todo_core::releasable(&list.to_rust()?)
        .into_iter()
        .map(|marker| marker.into_ts().map_err(JsError::from))
        .collect()
}

/// Acknowledges an exact release marker and returns the snapshot to persist.
///
/// # Errors
/// Rejects malformed inputs or a changed binding.
#[wasm_bindgen]
pub fn acknowledge_release(
    list: &Ts<TodoList>,
    execution: &Ts<todo_core::ExecutionRef>,
    binding: &Ts<todo_core::TaskBinding>,
) -> Result<Ts<Change>, JsError> {
    let mut list = list.to_rust()?;
    let persist =
        todo_core::acknowledge_release(&mut list, &execution.to_rust()?, &binding.to_rust()?)?;
    Ok(Change { list, persist }.into_ts()?)
}

/// Records the release of a binding the provider gave up before release markers existed,
/// and returns the snapshot to persist.
///
/// # Errors
/// Rejects malformed inputs or a unit this list does not hold.
#[wasm_bindgen]
pub fn adopt_release(
    list: &Ts<TodoList>,
    binding: &Ts<todo_core::TaskBinding>,
) -> Result<Ts<Change>, JsError> {
    let mut list = list.to_rust()?;
    let persist = todo_core::adopt_release(&mut list, &binding.to_rust()?)?;
    Ok(Change { list, persist }.into_ts()?)
}

/// Prevents mutations of revisions with an in-flight tool call.
///
/// # Errors
/// Rejects closure, replacement or alteration of any leased revision.
#[wasm_bindgen]
pub fn protect(
    before: &Ts<TodoList>,
    after: &Ts<TodoList>,
    leases: Vec<Ts<todo_core::UnitRef>>,
) -> Result<(), JsError> {
    let leases = leases
        .into_iter()
        .map(|lease| lease.to_rust())
        .collect::<Result<Vec<_>, _>>()?;
    Ok(todo_core::protect(
        &before.to_rust()?,
        &after.to_rust()?,
        &leases,
    )?)
}

/// Computes completion policy from branch facts.
///
/// # Errors
///
/// Throws for malformed facts.
#[wasm_bindgen]
pub fn completion_reminder(facts: &Ts<ReminderHistory>) -> Result<Option<String>, JsError> {
    Ok(todo_core::completion_reminder(&facts.to_rust()?.facts))
}

/// The model-facing summary of `list`.
///
/// # Errors
///
/// Throws when `list` is not a valid todo list.
#[wasm_bindgen]
pub fn view(list: &Ts<TodoList>) -> Result<String, JsError> {
    Ok(todo_core::view(&list.to_rust()?))
}

/// Typed status groups of `list`: always four sections, in a fixed order.
///
/// # Errors
///
/// Throws when `list` is not a valid todo list.
#[wasm_bindgen]
pub fn sections(list: &Ts<TodoList>) -> Result<Vec<Ts<TodoSection>>, JsError> {
    todo_core::sections(&list.to_rust()?)
        .into_iter()
        .map(|section| section.into_ts().map_err(JsError::from))
        .collect()
}

/// Human-facing rows for `list`, or `undefined` for an empty list.
///
/// # Errors
///
/// Throws when `list` is not a valid todo list.
#[wasm_bindgen]
pub fn widget(list: &Ts<TodoList>, expanded: bool) -> Result<Option<Vec<Ts<WidgetRow>>>, JsError> {
    todo_core::widget(&list.to_rust()?, expanded)
        .map(|rows| {
            rows.into_iter()
                .map(|row| row.into_ts().map_err(JsError::from))
                .collect()
        })
        .transpose()
}
