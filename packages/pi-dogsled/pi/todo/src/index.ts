import type { ApprovedPlan, PlanContext } from "./plan-approved.ts";
import type { ExtensionAPI, ExtensionContext } from "@earendil-works/pi-coding-agent";
import { ownsTodo, settle } from "./lifecycle.ts";
import { parameters, withRepository } from "./schema.ts";
import type { Origin } from "./schema.ts";
import { PlanApprovedHandoff } from "./plan-approved.ts";
import { TaskProvider } from "./provider.ts";
import type { TaskProviderV1 } from "./provider-contract.ts";
import { TodoPresentation } from "./presentation.ts";
import { TodoWork } from "./work.ts";
import type { WorkHost } from "./work.ts";
import { WorkerImport } from "./handoff.ts";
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

interface TodoOptions {
  readonly afterClose?: (ctx: ExtensionContext) => Promise<void>;
  readonly origin?: Origin;
  readonly seedPath?: () => string | undefined;
}

interface TodoParts {
  readonly tasks: () => TaskProviderV1 | undefined;
  readonly approve: (plan: ApprovedPlan, ctx: PlanContext) => void;
  readonly work: TodoWork;
}

const success = 0,
  registerTodoTool = (
    pi: Readonly<Pick<TodoAPI, "registerTool" | "exec">>,
    provider: Readonly<TaskProvider>,
    work: Readonly<TodoWork>,
    presentation: Readonly<TodoPresentation>,
    options: TodoOptions,
  ): void => {
    const origin: Origin =
      options.origin ??
      (async (cwd) => {
        const remote = await pi.exec("git", ["remote", "get-url", "origin"], { cwd });
        return remote.code === success ? remote.stdout : undefined;
      });
    pi.registerTool({
      description: "Track work by ID.",
      async execute(_toolCallId, params, _signal, _onUpdate, ctx) {
        const session = ctx.sessionManager.getSessionId(),
          leaf = ctx.sessionManager.getLeafId(),
          request = await withRepository(params, origin, ctx.cwd);
        if (
          ctx.sessionManager.getSessionId() !== session ||
          ctx.sessionManager.getLeafId() !== leaf
        ) {
          throw new Error("STALE_ORIGIN: branch changed while reading checkout identity");
        }
        const result = provider.run(request.params, ctx, request.repositoryId);
        work.publish(ctx);
        presentation.refresh(ctx);
        if (params.op === "done" || params.op === "drop") {
          await options.afterClose?.(ctx);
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
   * @param {TodoOptions} options Executor-owned transport.
   * @returns {TodoParts} Direct task and presentation capabilities.
   */
  createTodo = (pi: TodoAPI, options: TodoOptions = {}): TodoParts => {
    const handoff = new PlanApprovedHandoff(pi),
      presentation = new TodoPresentation(),
      work = new TodoWork(pi, presentation),
      provider = new TaskProvider(pi),
      workerImport = new WorkerImport(pi, provider, options.seedPath);
    work.register(pi);
    provider.register();
    registerGate(pi, provider);
    registerTodoTool(pi, provider, work, presentation, options);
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
export type { TodoOptions, TodoParts };
