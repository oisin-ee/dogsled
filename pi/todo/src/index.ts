import type { ApprovedPlan, PlanContext } from "./plan-approved.ts";
import type { ExtensionAPI, ExtensionContext } from "@earendil-works/pi-coding-agent";
import { ownsTodo, settle } from "./lifecycle.ts";
import { PlanApprovedHandoff } from "./plan-approved.ts";
import { TaskProvider } from "./provider.ts";
import type { TaskProviderV1 } from "./provider-contract.ts";
import { TodoPresentation } from "./presentation.ts";
import { TodoWork } from "./work.ts";
import type { WorkHost } from "./work.ts";
import { WorkerImport } from "./handoff.ts";
import { parameters } from "./schema.ts";
import { registerGate } from "./gate.ts";

type TodoAPI = WorkHost & { readonly events: Readonly<ExtensionAPI["events"]> } & Readonly<
    Pick<
      ExtensionAPI,
      | "appendEntry"
      | "getAllTools"
      | "exec"
      | "on"
      | "registerCommand"
      | "registerShortcut"
      | "registerTool"
      | "sendMessage"
    >
  >;

interface TodoParts {
  readonly tasks: () => TaskProviderV1 | undefined;
  readonly approve: (plan: ApprovedPlan, ctx: PlanContext) => void;
  readonly work: TodoWork;
}

type AfterClose = (ctx: ExtensionContext) => Promise<void>;

const registerTodoTool = (
    pi: Readonly<Pick<TodoAPI, "registerTool">>,
    provider: Readonly<TaskProvider>,
    work: Readonly<TodoWork>,
    presentation: Readonly<TodoPresentation>,
    afterClose: AfterClose | undefined,
  ): void => {
    pi.registerTool({
      description: "Track branch work by ID.",
      async execute(_toolCallId, params, _signal, _onUpdate, ctx) {
        const result = provider.run(params, ctx);
        work.publish(ctx);
        presentation.refresh(ctx);
        if (params.op === "done" || params.op === "drop") {
          await afterClose?.(ctx);
        }
        return result;
      },
      executionMode: "sequential",
      label: "Todo",
      name: "todo",
      parameters,
    });
  },
  /**
   * Registers the branch-backed todo tool and exposes its in-process capabilities.
   * @param {TodoAPI} pi The extension API methods used here.
   * @param {object} options Executor-owned startup transport.
   * @returns {TodoParts} Direct task and presentation capabilities.
   */
  createTodo = (
    pi: TodoAPI,
    options: {
      readonly seedPath?: () => string | undefined;
      readonly afterClose?: AfterClose;
    } = {},
  ): TodoParts => {
    const handoff = new PlanApprovedHandoff(pi),
      presentation = new TodoPresentation(),
      work = new TodoWork(pi, presentation),
      provider = new TaskProvider(pi),
      workerImport = new WorkerImport(pi, provider, options.seedPath);
    work.register(pi);
    provider.register();
    registerGate(pi, provider);
    registerTodoTool(pi, provider, work, presentation, options.afterClose);
    pi.on("session_start", async (event, ctx) => {
      provider.context(ctx);
      await workerImport.start(event, ctx);
      presentation.start(pi, ctx);
      work.start(ctx);
    });
    pi.on("session_shutdown", () => {
      provider.stop();
      work.stop();
    });
    pi.on("session_tree", (_event, ctx) => {
      provider.context(ctx);
      if (ownsTodo(pi)) {
        work.publish(ctx);
        presentation.reset(ctx);
      }
    });
    pi.on("agent_before_settle", (event, ctx) => settle(pi, event, ctx));
    return {
      approve: handoff.approve.bind(handoff),
      tasks: (): TaskProviderV1 | undefined => (ownsTodo(pi) ? provider.capability() : undefined),
      work,
    };
  };

/**
 * Registers the standalone extension entry point.
 * @param {TodoAPI} pi The extension API methods used here.
 */
export default function piTodo(pi: TodoAPI): void {
  createTodo(pi);
}

export { createTodo };
export type { TodoParts };
