import {
  ExtensionRunner,
  ModelRegistry,
  ModelRuntime,
  SessionManager,
  createExtensionRuntime,
} from "@earendil-works/pi-coding-agent";
import { InMemoryCredentialStore, InMemoryModelsStore } from "@earendil-works/pi-ai";
import { childId, contract, first, firstId, second, third } from "./contract-fixture.ts";
import { describe, expect, it, vi } from "vitest";
import { TaskProvider } from "./provider.ts";
import type { TodoOptions } from "./index.ts";
import { WorkerImport } from "./handoff.ts";
import { branchSnapshot } from "./state.ts";
import { createTodo } from "./index.ts";
import { registration } from "./registration-fixture.ts";

/**
 * Loads index against a real in-memory Pi session and context.
 * @param {TodoOptions} options Executor-provided inputs.
 * @returns {Promise<object>} Registered execution with native branch persistence.
 */
const caller = async (
  options?: TodoOptions,
): Promise<{
  session: SessionManager;
  call: ReturnType<typeof registration>["tools"][number]["execute"];
  runner: ExtensionRunner;
  api: ReturnType<typeof registration>["api"];
}> => {
  const session = SessionManager.inMemory(),
    registered = registration(session),
    runtime = await ModelRuntime.create({
      credentials: new InMemoryCredentialStore(),
      modelsPath: null,
      modelsStore: new InMemoryModelsStore(),
      refreshOnCreate: false,
    }),
    runner = new ExtensionRunner(
      [],
      createExtensionRuntime(),
      ".",
      session,
      new ModelRegistry(runtime),
    );
  createTodo(registered.api, options);
  const tool = registered.tools.at(first);
  if (tool === undefined) {
    throw new Error("Expected registered todo tool");
  }
  return { api: registered.api, call: tool.execute, runner, session };
};

describe("worker seed path", () => {
  it("does not import an ordinary launch", { timeout: 10_000 }, async () => {
    expect.hasAssertions();
    const test = await caller(),
      ctx = test.runner.createToolContext("startup", new AbortController().signal),
      abort = vi.fn<() => void>(),
      notify = vi.fn<() => void>(),
      importer = new WorkerImport(test.api, new TaskProvider(test.api));
    ctx.abort = abort;
    ctx.ui.notify = notify;
    await importer.start({ reason: "startup", type: "session_start" }, ctx);
    expect(abort).not.toHaveBeenCalled();
    expect(notify).not.toHaveBeenCalled();
    expect(test.session.getBranch()).toStrictEqual([]);
  });

  it.each([null, false, Number.NaN, "", " "])(
    "rejects an invalid seed path: %j",
    { timeout: 10_000 },
    async (path) => {
      expect.hasAssertions();
      const test = await caller(),
        ctx = test.runner.createToolContext("startup", new AbortController().signal),
        abort = vi.fn<() => void>(),
        notify = vi.fn<() => void>(),
        importer = new WorkerImport(test.api, new TaskProvider(test.api), (): unknown => path);
      ctx.abort = abort;
      ctx.ui.notify = notify;
      await importer.start({ reason: "startup", type: "session_start" }, ctx);
      expect(abort).toHaveBeenCalledExactlyOnceWith();
      expect(notify).toHaveBeenCalledExactlyOnceWith("IMPORT_FAILED: invalid seed path", "error");
      expect(test.session.getBranch()).toStrictEqual([]);
    },
  );
});

describe("checkout repository", () => {
  it("fills omitted repository IDs but preserves explicit IDs", { timeout: 10_000 }, async () => {
    expect.hasAssertions();
    const { call, runner, session } = await caller({
        origin: async () => "git@github.com:Owner/Repo.git",
      }),
      context = runner.createToolContext("todo", new AbortController().signal),
      implicit = Object.assign(contract(), { scope: { generates: [], owns: ["src/"], reads: [] } }),
      explicit = contract(),
      identity = "github.com/Owner/Repo",
      list = (): ReturnType<typeof branchSnapshot> => branchSnapshot(session.getBranch());
    await call(
      {
        items: [
          {
            content: "Outcome",
            subtasks: [
              { content: "Read", contract: implicit },
              { content: "Write", contract: explicit },
            ],
          },
        ],
        op: "init",
      },
      context,
    );
    const children = list().tasks.at(first)?.subtasks;
    expect(children?.at(first)?.unit?.draft.scope?.repositoryId).toBe(identity);
    expect(children?.at(second)?.unit?.draft.scope?.repositoryId).toBe(
      explicit.scope?.repositoryId,
    );
    await call({ items: [{ content: "Build", contract: implicit }], op: "append" }, context);
    expect(list().tasks.at(second)?.unit?.draft.scope?.repositoryId).toBe(identity);
    await call({ contract: implicit, op: "update", task: childId(list(), second) }, context);
    expect(list().tasks.at(first)?.subtasks?.at(second)?.unit?.draft.scope?.repositoryId).toBe(
      identity,
    );
  });
});

describe("missing checkout origin", () => {
  it(
    "does not write a unit with no repository ID or checkout origin",
    { timeout: 10_000 },
    async () => {
      expect.hasAssertions();
      const { call, runner, session } = await caller({
          origin: async (): Promise<undefined> => {
            // No remote URL in this checkout.
          },
        }),
        context = runner.createToolContext("todo", new AbortController().signal),
        implicit = Object.assign(contract(), {
          scope: { generates: [], owns: ["src/"], reads: [] },
        });
      await expect(
        call({ items: [{ content: "Build", contract: implicit }], op: "init" }, context),
      ).rejects.toThrow(
        "CONTRACT_INCOMPLETE: scope.repositoryId is required outside a checkout with an origin remote",
      );
      expect(session.getBranch()).toStrictEqual([]);
    },
  );
});

describe("registered todo execution", () => {
  it(
    "uses real Pi session IDs and append provenance through index",
    { timeout: 10_000 },
    async () => {
      expect.hasAssertions();
      const { call, runner, session } = await caller(),
        context = runner.createToolContext("todo", new AbortController().signal);
      await call(
        {
          items: [{ content: "Build", contract: contract(), key: "build" }],
          op: "init",
          start: "build",
        },
        context,
      );
      const list = branchSnapshot(session.getBranch()),
        unit = list.tasks.at(first)?.unit;
      expect(unit?.reference).toMatchObject({
        contractEntryId: session.getLeafId(),
        revision: 1,
        sessionId: session.getSessionId(),
      });
      expect(unit?.localSessionId).toBe(session.getSessionId());
      await call({ evidence: "tests passed", op: "done", task: firstId(list) }, context);
      expect(branchSnapshot(session.getBranch()).tasks.at(first)?.status).toBe("completed");
      expect(session.getBranch()).toHaveLength(third);
    },
  );
});
