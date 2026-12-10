import { contract, first, firstId, rootId, second, third } from "./contract-fixture.ts";
import { describe, expect, it } from "vitest";
import type { RuntimeFixture } from "./runtime-fixture.ts";
import type { ToolCallEventResult } from "@earendil-works/pi-coding-agent";
import { branchSnapshot } from "./state.ts";
import { checkoutFixture } from "./import-fixture.ts";
import { runtimeFixture } from "./runtime-fixture.ts";
import { value } from "./provider-fixture.ts";

interface CheckoutRuntime extends Pick<RuntimeFixture, "provider" | "todo"> {
  readonly session: {
    readonly extensionRunner: Readonly<
      Pick<RuntimeFixture["session"]["extensionRunner"], "emitToolCall">
    >;
  };
  readonly manager: Readonly<
    Pick<RuntimeFixture["manager"], "getBranch" | "getLeafId" | "getSessionId">
  >;
}

const execution = { executor: "dogsled", ownerId: "owner", requestId: "child" },
  worker = { kind: "worker", profile: "writer" } as const,
  pendingChild = async (
    test: CheckoutRuntime,
  ): Promise<{ child: string; docs: string; integrate: string }> => {
    await test.todo({
      items: [
        {
          content: "Child",
          contract: Object.assign(contract(), { assignment: worker }),
          key: "child",
        },
        { content: "Integrate", contract: { dependsOn: ["child"] } },
        "Update docs",
      ],
      op: "init",
    });
    const list = branchSnapshot(test.manager.getBranch()),
      child = firstId(list),
      provider = test.provider(),
      inspected = value(provider.inspect(child));
    value(provider.claim({ execution, expected: inspected.ref }));
    return { child, docs: rootId(list, third), integrate: rootId(list, second) };
  },
  wait = async (test: CheckoutRuntime): Promise<ToolCallEventResult | undefined> =>
    test.session.extensionRunner.emitToolCall({
      input: { kind: "waiting", message: "Waiting for the child result." },
      toolCallId: "wait",
      toolName: "end_turn",
      type: "tool_call",
    }),
  inCheckout = async (exercise: (test: CheckoutRuntime) => Promise<void>): Promise<void> => {
    const checkout = await checkoutFixture();
    try {
      const test = await runtimeFixture(undefined, false, checkout);
      try {
        await exercise(test);
      } finally {
        test.session.dispose();
      }
    } finally {
      await checkout.close();
    }
  };

describe("solo work in a checkout", () => {
  it(
    "starts without a dispatch contract and refuses to claim an incomplete worker",
    { timeout: 20_000 },
    async () => {
      expect.hasAssertions();
      await inCheckout(async (test) => {
        await test.todo({
          items: [{ content: "Fix parser", key: "fix" }],
          op: "init",
          start: "fix",
        });
        const list = branchSnapshot(test.manager.getBranch()),
          unit = list.tasks.at(first)?.unit;
        expect(unit?.localSessionId).toBe(test.manager.getSessionId());
        expect(unit?.draft).toStrictEqual({
          assignment: { kind: "self" },
          dependsOn: [],
          scope: {
            generates: [],
            owns: [],
            reads: [],
            repositoryId: "github.com/oisin-ee/oisinpi",
          },
        });
        await test.todo({
          evidence: "Parser accepts the changed input",
          op: "done",
          task: firstId(list),
        });
        expect(branchSnapshot(test.manager.getBranch()).tasks.at(first)?.status).toBe("completed");
        await test.todo({
          items: [{ content: "Delegate", contract: { assignment: worker } }],
          op: "init",
        });
        const pending = branchSnapshot(test.manager.getBranch());
        expect(
          test.provider().claim({ execution, expected: pending.tasks.at(first)?.unit?.reference }),
        ).toMatchObject({
          error: { code: "CONTRACT_INCOMPLETE" },
          ok: false,
        });
      });
    },
  );
});

describe("waiting gate", () => {
  it(
    "reports the startable leaf and leaves child-dependent waits to Dogsled",
    { timeout: 20_000 },
    async () => {
      expect.hasAssertions();
      await inCheckout(async (test) => {
        const { child, docs, integrate } = await pendingChild(test),
          leaf = test.manager.getLeafId();
        await expect(wait(test)).resolves.toStrictEqual({
          block: true,
          reason: `READY_SELF: start todo unit ${docs} before waiting.`,
        });
        expect(test.manager.getLeafId()).toBe(leaf);
        await test.todo({ op: "start", task: docs });
        await test.todo({ evidence: "Docs updated", op: "done", task: docs });
        await expect(wait(test)).resolves.toStrictEqual({ block: false });
        await test.todo({ evidence: "Accepted the child result", op: "done", task: child });
        await expect(wait(test)).resolves.toStrictEqual({
          block: true,
          reason: `READY_SELF: start todo unit ${integrate} before waiting.`,
        });
      });
    },
  );
});
