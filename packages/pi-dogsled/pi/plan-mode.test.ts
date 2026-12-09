import assert from "node:assert/strict";
import { createServer, type Server } from "node:http";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import type { ExtensionContext, ToolCallEvent } from "@earendil-works/pi-coding-agent";
import { bashBlocked, PlanMode, planPathAllowed, type PlanHost } from "./plan-mode.ts";
import { PortalClient } from "./portal-client.ts";

interface Call { method: string; path: string; headers: Record<string, string | string[] | undefined>; body: string }

/** A serve that answers the read of one ask. */
function portal() {
	const calls: Call[] = [];
	const server = createServer((request, response) => {
		const chunks: Buffer[] = [];
		request.on("data", chunk => chunks.push(chunk as Buffer));
		request.on("end", () => {
			calls.push({ method: request.method ?? "", path: request.url ?? "", headers: request.headers, body: Buffer.concat(chunks).toString("utf8") });
			if (request.method === "GET" && request.url === "/api/hosts/local/asks/a1") {
				response.writeHead(200, { "content-type": "application/json" });
				response.end(JSON.stringify({ id: "a1", revisions: [{ n: 1, content: "# Plan 1" }, { n: 2, content: "# Plan 2" }] }));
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
