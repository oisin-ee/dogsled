import { contract, first, firstId, rootId, second, third } from "./contract-fixture.ts";
import { describe, expect, it } from "vitest";
import type { ToolCallEventResult } from "@earendil-works/pi-coding-agent";
import type { RuntimeFixture } from "./runtime-fixture.ts";
import { branchSnapshot } from "./state.ts";
import { checkoutFixture } from "./import-fixture.ts";
import { runtimeFixture } from "./runtime-fixture.ts";
import { value } from "./provider-fixture.ts";

const execution = { executor: "dogsled", ownerId: "owner", requestId: "child" },
  worker = { kind: "worker", profile: "writer" } as const,
  wait = async (test: RuntimeFixture): Promise<ToolCallEventResult | undefined> =>
    test.session.extensionRunner.emitToolCall({
      input: { kind: "waiting", message: "Waiting for the child result." },
      toolCallId: "wait",
      toolName: "end_turn",
      type: "tool_call",
    }),
  inCheckout = async (exercise: (test: RuntimeFixture) => Promise<void>): Promise<void> => {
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

describe("Pi waiting gate", () => {
  it(
    "reports the startable leaf and leaves child-dependent waits to Dogsled",
    { timeout: 20_000 },
    async () => {
      expect.hasAssertions();
      await inCheckout(async (test) => {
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
          integrate = rootId(list, second),
          docs = rootId(list, third);
        value(
          test.provider().claim({ execution, expected: value(test.provider().inspect(child)).ref }),
        );
        const leaf = test.manager.getLeafId();
        expect(await wait(test)).toStrictEqual({
          block: true,
          reason: `READY_SELF: start todo unit ${docs} before waiting.`,
        });
        expect(test.manager.getLeafId()).toBe(leaf);
        await test.todo({ op: "start", task: docs });
        expect((await wait(test))?.block).not.toBe(true);
        await test.todo({ op: "done", task: docs, evidence: "Docs updated" });
        expect((await wait(test))?.block).not.toBe(true);
        await test.todo({ op: "done", task: child, evidence: "Accepted the child result" });
        expect(await wait(test)).toStrictEqual({
          block: true,
          reason: `READY_SELF: start todo unit ${integrate} before waiting.`,
        });
      });
    },
  );
});
