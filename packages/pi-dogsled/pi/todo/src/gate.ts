import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";
import type { TaskProvider } from "./provider.ts";
import { ownsTodo } from "./lifecycle.ts";

interface GateCall {
  readonly toolName: string;
  readonly toolCallId: string;
  readonly input: Readonly<Record<string, unknown>>;
}

/** Planning selections that skip the activation check, exact provider and model IDs. */
const planningSelections = new Set(["plan-claude", "plan-gpt"]),
  /**
   * Whether the selected model is a planning selection.
   * @param {Readonly<object>} model Selected model, when the session has one.
   * @returns {boolean} Whether the activation check does not apply.
   */
  isPlanning = (model: { readonly provider?: string; readonly id?: string } | undefined): boolean =>
    model?.provider === "tier" && planningSelections.has(model.id ?? ""),
  /** Exact structured reads and workflow controls, never command-text inference. */
  controls = new Set([
    "ask",
    "codemode",
    "todo",
    "tool_search",
    "read",
    "ls",
    "find",
    "grep",
    "hypa_read",
    "hypa_ls",
    "hypa_find",
    "hypa_grep",
    "web_search",
    "web_fetch",
    "lsp_diagnostics",
    "ctx_search",
    "ctx_stats",
    "mcp__codebase_memory__search_graph",
    "mcp__codebase_memory__get_code_snippet",
    "mcp__codebase_memory__trace_path",
    "mcp__codebase_memory__detect_changes",
    "hindsight_search_pages",
    "hindsight_list_pages",
    "hindsight_read_page",
    "hindsight_ingest_document",
    "hindsight_reflect",
    "hindsight_sync_status",
    "hindsight_diagnose",
    "hindsight_capture_initiative",
    "mcp__dogsled__spawn",
    "mcp__dogsled__send",
    "mcp__dogsled__cancel",
    "mcp__dogsled__close",
    "end_turn",
    "mcp__dogsled__end_turn",
    // Recording a decision changes no work, and an agent can settle a question before a unit exists.
    "mcp__dogsled__decide",
    "mcp__dogsled__stop",
    "mcp__dogsled__read",
    "mcp__dogsled__status",
    "mcp__dogsled__inbox",
  ]),
  /**
   * @param {Readonly<TaskProvider>} provider Branch-backed task state.
   * @returns {object} A refusal for ready work, or permission to continue to Dogsled.
   */
  waitDecision = (provider: Readonly<TaskProvider>): { block: boolean; reason?: string } => {
    const ready = provider.readySelf();
    if (!ready.ok) {
      return { block: true, reason: ready.error.message };
    }
    return ready.value === undefined
      ? { block: false }
      : { block: true, reason: `READY_SELF: start todo unit ${ready.value} before waiting.` };
  },
  /**
   * Checks actual calls and leases execution-bearing calls.
   * @param {Readonly<ExtensionAPI>} pi Runtime hooks and metadata.
   * @param {Readonly<TaskProvider>} provider Task state and leases.
   */
  registerGate = (
    pi: Readonly<Pick<ExtensionAPI, "on" | "getAllTools">>,
    provider: Readonly<TaskProvider>,
  ): void => {
    pi.on("tool_call", (event: GateCall, ctx) => {
      if (!ownsTodo(pi)) {
        return { block: false };
      }
      provider.context(ctx);
      if (controls.has(event.toolName) || isPlanning(ctx.model)) {
        return (event.toolName === "end_turn" || event.toolName === "mcp__dogsled__end_turn") &&
          event.input["kind"] === "waiting"
          ? waitDecision(provider)
          : { block: false };
      }
      const active = provider.capability().active();
      if (!active.ok || active.value === null) {
        return {
          block: true,
          reason: active.ok
            ? "Start a local leaf with todo before shell, code, mutation, or unknown tools."
            : active.error.message,
        };
      }
      provider.lease(event.toolCallId, active.value.ref);
      return { block: false };
    });
    pi.on("tool_execution_end", (event: Readonly<{ toolCallId: string }>) => {
      provider.release(event.toolCallId);
    });
  };

export { registerGate };
