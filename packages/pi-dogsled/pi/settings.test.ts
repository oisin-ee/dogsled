import assert from "node:assert/strict";
import { test } from "node:test";
import type { ExtensionAPI, ExtensionContext } from "@earendil-works/pi-coding-agent";
import { fauxProvider } from "@earendil-works/pi-ai";
import { registerSettings, SessionSettings } from "./settings.ts";

const evidence = { session_file: "/tmp/session.jsonl", session_id: "session" };
const first = { ...fauxProvider().getModel(), provider: "first", id: "one", reasoning: true };
const second = { ...first, provider: "second", id: "two" };
function fixture() {
  let selected = first;
  let level: ReturnType<ExtensionAPI["getThinkingLevel"]> = "high";
  let allowed = true;
  const calls: { method: string; path: string; body: unknown }[] = [];
  const setters: string[] = [];
  const commands: ReturnType<ExtensionAPI["getCommands"]> = [];
  const handlers = new Map<string, (event: unknown, ctx: ExtensionContext) => void>();
  const pi = {
    registerFlag() {},
    getFlag() {
      return undefined;
    },
    on(name: string, handler: (event: unknown, ctx: ExtensionContext) => void) {
      handlers.set(name, handler);
    },
    async setModel(model: typeof first) {
      setters.push(`model:${model.id}`);
      if (allowed) selected = model;
      return allowed;
    },
    setThinkingLevel(value: typeof level) {
      setters.push(`thinking:${value}`);
      level = value;
    },
    getThinkingLevel: () => level,
    getCommands: () => commands,
  };
  const ctx = {
    get model() {
      return selected;
    },
    scopedModels: [],
    modelRegistry: {
      getAvailable: () => [first, second],
      find: (provider: string, id: string) =>
        [first, second].find((model) => model.provider === provider && model.id === id),
    },
    sessionManager: {
      getSessionFile: () => evidence.session_file,
      getSessionId: () => evidence.session_id,
    },
  } as unknown as ExtensionContext;
  const client = {
    async json<T>(method: string, path: string, body?: unknown): Promise<T> {
      calls.push({ method, path, body });
      return undefined as T;
    },
    async events(_path: string, signal: AbortSignal) {
      async function* stream() {
        await new Promise<void>((resolve) => {
          if (signal.aborted) resolve();
          else signal.addEventListener("abort", () => resolve(), { once: true });
        });
      }
      return stream();
    },
  };
  return {
    pi,
    ctx,
    client,
    calls,
    setters,
    commands,
    handlers,
    refuse: () => {
      allowed = false;
    },
  };
}
const change = (model = second) => ({
  id: "request",
  evidence,
  change: { model: { provider: model.provider, id: model.id }, thinking: "low" },
});

test("settings publish on session, model, and thinking events and stop at shutdown", async () => {
  const f = fixture();
  registerSettings(f.pi as unknown as ExtensionAPI, f.client, "w1:p1");
  f.handlers.get("session_start")!({}, f.ctx);
  await new Promise((resolve) => setImmediate(resolve));
  f.handlers.get("model_select")!({}, f.ctx);
  f.handlers.get("thinking_level_select")!({}, f.ctx);
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(f.calls.length, 3);
  for (const call of f.calls) {
    assert.equal(call.method, "PUT");
    assert.equal(call.path, "/api/agents/w1%3Ap1/settings");
    const body = call.body as {
      evidence: typeof evidence;
      settings: { model: unknown; thinking: string; models: unknown[] };
    };
    assert.deepEqual(body.evidence, evidence);
    assert.equal(body.settings.thinking, "high");
    assert.equal(body.settings.models.length, 2);
  }
  f.handlers.get("session_shutdown")!({}, f.ctx);
  f.handlers.get("model_select")!({}, f.ctx);
  assert.equal(f.calls.length, 3);
});

test("live settings apply model before thinking and return the actual settings", async () => {
  const f = fixture();
  const session = new SessionSettings(f.pi, f.client, "w1:p1", evidence, f.ctx);
  await session.apply(change());
  assert.deepEqual(f.setters, [`model:${second.id}`, "thinking:low"]);
  const body = f.calls[0]!.body as { settings: { model: unknown; thinking: string } };
  assert.deepEqual(body.settings.model, { provider: second.provider, id: second.id });
  assert.equal(body.settings.thinking, "low");
  session.stop();
});

test("a request without a change reports the commands Pi has loaded since it started", async () => {
  const f = fixture();
  const session = new SessionSettings(f.pi, f.client, "w1:p1", evidence, f.ctx);
  const source = { path: "/x", source: "local", scope: "user", origin: "top-level" } as const;
  f.commands.push(
    { name: "review", description: "Review\nthe diff\u0007 ", source: "extension", sourceInfo: source },
    { name: "review", description: "duplicate", source: "prompt", sourceInfo: source },
    { name: "two words", source: "prompt", sourceInfo: source },
    { name: "skill:research", description: "界".repeat(400), source: "skill", sourceInfo: source },
  );
  await session.apply({ id: "request", evidence });
  assert.deepEqual(f.setters, []);
  const call = f.calls[0]!;
  assert.equal(call.path, "/api/agents/w1%3Ap1/settings/requests/request/result");
  const listed = (call.body as { settings: { commands: { name: string; description?: string }[] } })
    .settings.commands;
  assert.deepEqual(
    listed.map((command) => command.name),
    ["review", "skill:research"],
  );
  assert.equal(listed[0]!.description, "Review the diff");
  assert.equal(listed[1]!.description, "界".repeat(300));
  session.stop();
});

test("a quit request is answered before Pi quits once, and a stale one is ignored", async () => {
  const f = fixture();
  const steps: string[] = [];
  const ctx = { ...f.ctx, shutdown: () => steps.push("shutdown") } as unknown as ExtensionContext;
  const session = new SessionSettings(f.pi, f.client, "w1:p1", evidence, ctx, () =>
    steps.push(`answered:${f.calls.length}`),
  );
  await session.quit({ id: "quit", evidence: { ...evidence, session_id: "old" }, quit: true });
  assert.deepEqual([f.calls.length, steps], [0, []]);
  await session.quit({ id: "quit", evidence, quit: true });
  await session.quit({ id: "again", evidence, quit: true });
  assert.deepEqual(
    f.calls.map((call) => call.path),
    [
      "/api/agents/w1%3Ap1/settings/requests/quit/result",
      "/api/agents/w1%3Ap1/settings/requests/again/result",
    ],
  );
  assert.deepEqual(steps, ["answered:1", "shutdown"]);
  assert.deepEqual(f.setters, []);
  session.stop();
});

test("false setModel reports credentials refusal without changing thinking", async () => {
  const f = fixture();
  f.refuse();
  const session = new SessionSettings(f.pi, f.client, "w1:p1", evidence, f.ctx);
  await session.apply(change());
  assert.deepEqual(f.setters, [`model:${second.id}`]);
  assert.equal(
    (f.calls[0]!.body as { error: string }).error,
    `no credentials for ${second.provider}`,
  );
  session.stop();
});

test("unknown models report an error and stale or stopped sessions are ignored", async () => {
  const f = fixture();
  const session = new SessionSettings(f.pi, f.client, "w1:p1", evidence, f.ctx);
  await session.apply({ ...change(), evidence: { ...evidence, session_id: "old" } });
  assert.equal(f.calls.length, 0);
  await session.apply({ ...change(), change: { model: { provider: "unknown", id: "missing" } } });
  assert.equal((f.calls[0]!.body as { error: string }).error, "unknown model");
  assert.equal(f.setters.length, 0);
  session.stop();
  await session.apply(change());
  assert.equal(f.calls.length, 1);
});

test("scoped choices lead the available catalogue without duplicates", async () => {
  const f = fixture();
  const scoped = { ...f.ctx, scopedModels: [{ model: second, thinkingLevel: "low" as const }] };
  const session = new SessionSettings(f.pi, f.client, "w1:p1", evidence, scoped);
  await session.publish();
  const settings = (
    f.calls[0]!.body as {
      settings: { models: { model: unknown; thinking: string[]; scoped: boolean }[] };
    }
  ).settings;
  assert.deepEqual(
    settings.models.map((choice) => choice.model),
    [
      { provider: second.provider, id: second.id },
      { provider: first.provider, id: first.id },
    ],
  );
  assert.deepEqual(
    settings.models.map((choice) => choice.scoped),
    [true, false],
  );
  assert.deepEqual(settings.models[0]!.model, { provider: second.provider, id: second.id });
  assert.ok(settings.models[0]!.thinking.includes("low"));
  session.stop();
});

test("publication limits model count and UTF-8 identity bytes", async () => {
  const f = fixture();
  const scoped = {
    ...f.ctx,
    scopedModels: Array.from({ length: 1002 }, (_, index) => ({
      model: { ...first, id: index === 0 ? "界".repeat(100) : `choice-${index}` },
      thinkingLevel: "high" as const,
    })),
  };
  const session = new SessionSettings(f.pi, f.client, "w1:p1", evidence, scoped);
  await session.publish();
  const body = f.calls[0]!.body as { settings: { models: { model: { id: string } }[] } };
  assert.equal(body.settings.models.length, 1000);
  assert.equal(body.settings.models[0]!.model.id, "choice-1");
  assert.ok(body.settings.models.every((choice) => Buffer.byteLength(choice.model.id) <= 256));
  session.stop();
});
