import assert from "node:assert/strict";
import { channel } from "node:diagnostics_channel";
import { createServer, type Server } from "node:http";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import type { ExtensionContext, ToolCallEvent } from "@earendil-works/pi-coding-agent";
import { bashBlocked, PlanMode, planPathAllowed, registerPlanMode, type PlanHost } from "./plan-mode.ts";
import { runtimeFixture } from "./todo/src/runtime-fixture.ts";
import { PortalClient } from "./portal-client.ts";
import { ServeClient } from "./serve-client.ts";

interface Call { method: string; path: string; headers: Record<string, string | string[] | undefined>; body: string }

const DECISION = { review_id: "rev-1", path: "/repo/plans/plan.md", decision: "approved", message: "Looks good.", plan_content: "# Plan" };

/** A portal that answers the review, decision, and stream routes. */
function portal(decisions: string[] = [], reviews: { id: string; revision: number; approved?: boolean }[] = [{ id: "rev-1", revision: 7 }]) {
	const calls: Call[] = [];
	let submitted = 0;
	const server = createServer((request, response) => {
		const chunks: Buffer[] = [];
		request.on("data", chunk => chunks.push(chunk as Buffer));
		request.on("end", () => {
			calls.push({ method: request.method ?? "", path: request.url ?? "", headers: request.headers, body: Buffer.concat(chunks).toString("utf8") });
			if (request.method === "POST" && request.url === "/api/reviews") {
				response.writeHead(200, { "content-type": "application/json" });
				response.end(JSON.stringify(reviews[Math.min(submitted++, reviews.length - 1)]));
				return;
			}
			if (request.method === "GET" && request.url === "/api/hosts/local/asks/a1") {
				response.writeHead(200, { "content-type": "application/json" });
				response.end(JSON.stringify({ id: "a1", revisions: [{ n: 1, content: "# Plan 1" }, { n: 2, content: "# Plan 2" }] }));
				return;
			}
			if (request.method === "POST" && request.url === "/api/decisions/rev-1/ack") {
				response.writeHead(204);
				response.end();
				return;
			}
			if (request.method === "GET" && request.url === "/api/sessions/session-1/decisions") {
				response.writeHead(200, { "content-type": "text/event-stream" });
				for (const decision of decisions) response.write(`event: decision\ndata: ${decision}\n\n`);
				response.end();
				return;
			}
			response.writeHead(404);
			response.end();
		});
	});
	return { calls, server };
}

async function listen(server: Server): Promise<number> {
	await new Promise<void>(resolve => server.listen(0, "127.0.0.1", resolve));
	const address = server.address();
	assert.ok(address && typeof address === "object");
	return address.port;
}

/** A state directory with a portal token, and an environment that points at the fake server. */
function environment(port: number): NodeJS.ProcessEnv {
	const state = mkdtempSync(join(tmpdir(), "dogsled-portal-"));
	mkdirSync(join(state, "web"));
	writeFileSync(join(state, "web", "token"), "secret-token");
	return { DOGSLED_STATE: state, DOGSLED_WEB_PORT: String(port) };
}

function context(cwd = "/repo"): ExtensionContext {
	return { cwd, isIdle: () => true, sessionManager: { getSessionId: () => "session-1" } } as unknown as ExtensionContext;
}

/** A host that records plan-mode messages. */
function host() {
	const sent: string[] = [];
	const messages: unknown[] = [];
	const plan: PlanHost = {
		sendUserMessage(content) { sent.push(content); },
		sendMessage(message) { messages.push(message); },
	};
	return { plan, sent, messages };
}

function call(toolName: string, input: unknown): ToolCallEvent {
	return { type: "tool_call", toolName, toolCallId: "c1", input } as unknown as ToolCallEvent;
}

test("planning lets a markdown file change and blocks every other write", async () => {
	const p = portal();
	const port = await listen(p.server);
	p.server.close();
	const mode = new PlanMode(host().plan, () => {}, new PortalClient(environment(port)));
	const ctx = context();
	assert.equal(await mode.gate(call("write", { path: "src/x.rs" }), ctx), undefined);
	mode.start();
	const blocked = await mode.gate(call("write", { path: "src/x.rs" }), ctx);
	assert.equal(blocked?.block, true);
	assert.match(String(blocked?.reason), /markdown file/);
	assert.equal(await mode.gate(call("write", { path: "plans/x.md" }), ctx), undefined);
	assert.equal(await mode.gate(call("edit", { path: "plans/x.mdx" }), ctx), undefined);
	assert.equal(await mode.gate(call("read", { path: "src/x.rs" }), ctx), undefined);
});

test("planning off lets every write through", async () => {
	const p = portal();
	const port = await listen(p.server);
	p.server.close();
	const mode = new PlanMode(host().plan, () => {}, new PortalClient(environment(port)));
	const ctx = context();
	assert.equal(await mode.gate(call("write", { path: "src/x.rs" }), ctx), undefined);
	assert.equal(await mode.gate(call("write", { path: "plans/x.md" }), ctx), undefined);
});

test("a plan path must stay inside the working directory", () => {
	assert.equal(planPathAllowed("plans/x.md", "/repo"), true);
	assert.equal(planPathAllowed("/repo/plans/x.md", "/repo"), true);
	assert.equal(planPathAllowed("../outside.md", "/repo"), false);
	assert.equal(planPathAllowed("/etc/notes.md", "/repo"), false);
	assert.equal(planPathAllowed("plans/x.txt", "/repo"), false);
	assert.equal(planPathAllowed("plans/x.MD", "/repo"), true);
});

test("planning blocks a bash command that changes files", async () => {
	const p = portal();
	const port = await listen(p.server);
	p.server.close();
	const mode = new PlanMode(host().plan, () => {}, new PortalClient(environment(port)));
	const ctx = context();
	mode.start();
	const blocked = await mode.gate(call("bash", { command: "echo hi > out.txt" }), ctx);
	assert.equal(blocked?.block, true);
	assert.equal(await mode.gate(call("bash", { command: "ls -la" }), ctx), undefined);
	assert.equal(await mode.gate(call("bash", { command: "echo hi > /dev/null" }), ctx), undefined);
	assert.equal(await mode.gate(call("bash", { command: "git status" }), ctx), undefined);
	assert.equal(bashBlocked("rm -rf build"), "rm");
	assert.equal(bashBlocked("git commit -m x"), "git commit");
	assert.equal(bashBlocked("npm install lodash"), "npm install");
	assert.equal(bashBlocked("cat file > /dev/null"), undefined);
	assert.equal(bashBlocked("cmd 2>&1"), undefined);
	assert.equal(bashBlocked("cmd 2> err.txt"), "a write redirect");
	assert.equal(bashBlocked("echo 'rm -rf /'"), undefined);
});

test("submit_plan posts the plan and returns its revision and link", async t => {
	const p = portal();
	const port = await listen(p.server);
	t.after(() => p.server.close());
	const h = host();
	const mode = new PlanMode(h.plan, () => {}, new PortalClient(environment(port)));
	const ctx = context();
	const dir = mkdtempSync(join(tmpdir(), "dogsled-plan-"));
	const file = join(dir, "plan.md");
	writeFileSync(file, "# Plan\n\nStep one.");
	const review = await mode.submit(file, ctx);
	assert.deepEqual(review, { id: "rev-1", revision: 7, url: `http://127.0.0.1:${port}/?review=rev-1` });
	const post = p.calls.find(call => call.method === "POST" && call.path === "/api/reviews");
	assert.ok(post);
	assert.equal(post.headers["authorization"], "Bearer secret-token");
	assert.equal(post.headers["origin"], undefined);
	assert.deepEqual(JSON.parse(post.body), { path: file, content: "# Plan\n\nStep one.", pane: process.env["HERDR_PANE_ID"] ?? "", session: "session-1", cwd: "/repo" });
	mode.stopWatching();
});

test("plan reviews return links without launching a browser for any revision", async t => {
	const p = portal([], [{ id: "rev-1", revision: 1 }, { id: "rev-1", revision: 2 }, { id: "rev &2", revision: 1 }, { id: "auto", revision: 1, approved: true }]);
	const port = await listen(p.server);
	t.after(() => p.server.close());
	const directory = mkdtempSync(join(tmpdir(), "dogsled-plan-open-"));
	t.after(() => rmSync(directory, { recursive: true, force: true }));
	const file = join(directory, "plan.md");
	writeFileSync(file, "# Plan");
	// Observe child processes at the OS boundary; never launch a real browser on regression.
	const path = process.env.PATH;
	process.env.PATH = directory;
	const children = channel("child_process");
	const launched = t.mock.fn();
	children.subscribe(launched);
	t.after(() => { children.unsubscribe(launched); if (path === undefined) delete process.env.PATH; else process.env.PATH = path; });
	const mode = new PlanMode(host().plan, () => {}, new PortalClient(environment(port)));
	t.after(() => mode.stopWatching());
	const firstUrl = `http://127.0.0.1:${port}/?review=rev-1`;
	assert.deepEqual(await mode.submit(file, context()), { id: "rev-1", revision: 1, url: firstUrl });
	writeFileSync(file, "# Revised plan");
	assert.deepEqual(await mode.submit(file, context()), { id: "rev-1", revision: 2, url: firstUrl });
	const nextUrl = `http://127.0.0.1:${port}/?review=rev%20%262`;
	assert.deepEqual(await mode.submit(file, context()), { id: "rev &2", revision: 1, url: nextUrl });
	await mode.submit(file, context());
	assert.equal(launched.mock.callCount(), 0);
});

test("an agent without an active todo can submit a plan and submit again after approval", async t => {
	const p = portal([], [{ id: "rev-1", revision: 1 }]);
	const port = await listen(p.server);
	t.after(() => p.server.close());
	const directory = mkdtempSync(join(tmpdir(), "dogsled-plan-tool-"));
	t.after(() => rmSync(directory, { recursive: true, force: true }));
	const file = join(directory, "plan.md");
	writeFileSync(file, "# Plan");
	let mode: PlanMode | undefined;
	const agent = await runtimeFixture(pi => {
		mode = registerPlanMode(pi, () => {}, new PortalClient(environment(port)));
	});
	t.after(() => { mode?.stopWatching(); agent.session.dispose(); });
	assert.ok(mode);
	await agent.call("submit_plan", { filePath: file });
	const url = `http://127.0.0.1:${port}/?review=rev-1`;
	const result = agent.session.messages.find(message => message.role === "toolResult");
	assert.ok(result?.content.some(item => item.type === "text" && item.text.includes(url)));
	await mode.decision(JSON.stringify({ ...DECISION, message: "" }), context());
	await agent.call("submit_plan", { filePath: file });
	assert.equal(p.calls.filter(call => call.method === "POST" && call.path === "/api/reviews").length, 2);
});

test("a decision is delivered, acknowledged, and handed on through the approval callback", async t => {
	const p = portal();
	const port = await listen(p.server);
	t.after(() => p.server.close());
	const h = host();
	const mode = new PlanMode(h.plan, plan => { approved.push(plan); }, new PortalClient(environment(port)));
	const ctx = context();
	const approved: unknown[] = [];
	await mode.decision(JSON.stringify(DECISION), ctx);
	assert.deepEqual(h.sent, ["Looks good."]);
	assert.ok(p.calls.some(call => call.method === "POST" && call.path === "/api/decisions/rev-1/ack"));
	assert.deepEqual(approved, [{ cwd: "/repo", planFilePath: "/repo/plans/plan.md", planContent: "# Plan", feedback: "Looks good." }]);
});

test("an approved plan ask hands the approved revision to todo once and ends planning; other outcomes do not", async t => {
	const p = portal();
	const port = await listen(p.server);
	t.after(() => p.server.close());
	const approved: unknown[] = [];
	const mode = new PlanMode(host().plan, plan => { approved.push(plan); }, new PortalClient(environment(port)));
	const ctx = context();
	const answer = (outcome: string) => ({ id: `answer-a1-2-${outcome}`, kind: "answer", sender: "your owner", text: "User approved the plan.", created_ms: 1, ask: { ask: "a1", revision: 2, path: "plans/plan.md", outcome } as const });
	mode.start();
	await mode.outcome({ ...answer("request_changes"), ask: { ...answer("x").ask, outcome: "request_changes" } }, ctx);
	assert.deepEqual(approved, []);
	assert.equal(mode.active, true);
	await mode.outcome({ ...answer("x"), ask: { ...answer("x").ask, outcome: "approve" } }, ctx);
	await mode.outcome({ ...answer("y"), ask: { ...answer("y").ask, outcome: "approve" } }, ctx);
	assert.deepEqual(approved, [{ cwd: "/repo", planFilePath: "/repo/plans/plan.md", planContent: "# Plan 2", feedback: "User approved the plan." }]);
	assert.equal(mode.active, false);
});

test("a decision that arrives while the agent is busy is steered into the running turn", async t => {
	const p = portal();
	const port = await listen(p.server);
	t.after(() => p.server.close());
	const h = host();
	const steered: unknown[] = [];
	h.plan.sendUserMessage = (content: string, options?: { deliverAs?: string }) => { steered.push([content, options?.deliverAs]); };
	const mode = new PlanMode(h.plan, () => {}, new PortalClient(environment(port)));
	const ctx = { ...context(), isIdle: () => false } as unknown as ExtensionContext;
	await mode.decision(JSON.stringify(DECISION), ctx);
	assert.deepEqual(steered, [["Looks good.", "steer"]]);
});

test("an acknowledged decision is not delivered twice", async t => {
	const p = portal();
	const port = await listen(p.server);
	t.after(() => p.server.close());
	const h = host();
	const mode = new PlanMode(h.plan, () => {}, new PortalClient(environment(port)));
	const ctx = context();
	await mode.decision(JSON.stringify(DECISION), ctx);
	await mode.decision(JSON.stringify(DECISION), ctx);
	assert.deepEqual(h.sent, ["Looks good."]);
});

test("a reconnected decisions stream does not deliver an acknowledged decision twice", async t => {
	const p = portal([JSON.stringify(DECISION)]);
	const port = await listen(p.server);
	t.after(() => p.server.close());
	const h = host();
	const mode = new PlanMode(h.plan, () => {}, new PortalClient(environment(port)));
	const ctx = context();
	const dir = mkdtempSync(join(tmpdir(), "dogsled-plan-"));
	const file = join(dir, "plan.md");
	writeFileSync(file, "# Plan");
	// The stream ends after the decision, so the mode reconnects and reads it again.
	try {
		await mode.submit(file, ctx);
		const deadline = Date.now() + 5_000;
		while (p.calls.filter(call => call.path === "/api/sessions/session-1/decisions").length < 2 && Date.now() < deadline) {
			await new Promise(resolve => setTimeout(resolve, 50));
		}
		assert.deepEqual(h.sent, ["Looks good."]);
		assert.equal(p.calls.filter(call => call.path === "/api/decisions/rev-1/ack").length, 1);
		assert.ok(p.calls.filter(call => call.path === "/api/sessions/session-1/decisions").length >= 2, "the stream reconnected");
	} finally {
		mode.stopWatching();
	}
});

test("serve owns review submission, decision events and acknowledgement without a portal", async t => {
	const directory = mkdtempSync(join(tmpdir(), "dogsled-review-serve-"));
	const socket = join(directory, "producer.sock");
	const path = join(directory, "plan.md");
	writeFileSync(path, "# Plan");
	const p = portal([JSON.stringify(DECISION)]);
	await new Promise<void>(resolve => p.server.listen(socket, resolve));
	const h = host();
	const mode = new PlanMode(h.plan, () => {}, new ServeClient({ DOGSLED_STATE: directory }));
	t.after(async () => {
		mode.stopWatching();
		await new Promise<void>(resolve => { p.server.closeAllConnections(); p.server.close(() => resolve()); });
		rmSync(directory, { recursive: true, force: true });
	});
	const created = await mode.submit(path, context());
	assert.ok("id" in created);
	await until(() => p.calls.some(call => call.path.endsWith("/ack")));
	assert.deepEqual(h.sent, ["Looks good."]);
	assert.ok(p.calls.every(call => call.headers["authorization"] === undefined));
});

async function until(condition: () => boolean): Promise<void> {
	const deadline = Date.now() + 5_000;
	while (!condition() && Date.now() < deadline) await new Promise(resolve => setTimeout(resolve, 10));
	assert.ok(condition(), "the background review completed");
}

test("an unreachable serve reports the error instead of starting a separate review", async t => {
	const directory = mkdtempSync(join(tmpdir(), "dogsled-review-offline-"));
	t.after(() => rmSync(directory, { recursive: true, force: true }));
	const file = join(directory, "plan.md");
	writeFileSync(file, "# Plan");
	const mode = new PlanMode(host().plan, () => {}, new ServeClient({ DOGSLED_STATE: directory, PATH: directory }));
	await assert.rejects(() => mode.submit(file, context()), /dogsled serve is not running/);
});

test("a portal HTTP refusal does not launch a fallback", async t => {
	const server = createServer((_request, response) => { response.writeHead(403); response.end("refused"); });
	const port = await listen(server);
	t.after(() => server.close());
	const dir = mkdtempSync(join(tmpdir(), "dogsled-plan-refused-"));
	t.after(() => rmSync(dir, { recursive: true, force: true }));
	const file = join(dir, "plan.md");
	writeFileSync(file, "# Plan");
	const mode = new PlanMode(host().plan, () => {}, new PortalClient(environment(port)));
	await assert.rejects(() => mode.submit(file, context()), /403 refused/);
});

test("entering planning frames the task once", async () => {
	const p = portal();
	const port = await listen(p.server);
	p.server.close();
	const h = host();
	const mode = new PlanMode(h.plan, () => {}, new PortalClient(environment(port)));
	mode.start();
	assert.equal(h.messages.length, 1);
	assert.match(String((h.messages[0] as { content: string }).content), /markdown/);
	mode.start();
	assert.equal(h.messages.length, 1);
});
