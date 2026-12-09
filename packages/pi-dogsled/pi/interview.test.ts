import assert from "node:assert/strict";
import { createServer, type Server } from "node:http";
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { DefaultResourceLoader, ModelRuntime, SessionManager, SettingsManager, createAgentSession, createEventBus, type ExtensionFactory, type ExtensionToolContext, type ToolDefinition } from "@earendil-works/pi-coding-agent";
import { InMemoryCredentialStore, InMemoryModelsStore } from "@earendil-works/pi-ai";
import { fauxProvider, fauxAssistantMessage, fauxToolCall } from "@earendil-works/pi-ai/providers/faux";
import { InterviewTool, loadQuestions, registerInterview } from "./interview.ts";
import { PortalClient } from "./portal-client.ts";
import { ServeClient } from "./serve-client.ts";

interface Call { method: string; path: string; headers: Record<string, string | string[] | undefined>; body: string }

const ANSWER = { id: "q-1", responses: [{ id: "q1", value: "B" }], text: "User completed the interview form.\n\nAnswered responses:\n- Which one?: B" };
const DISMISSED = { id: "q-1", dismissed: true };

/** A rejection as dogsled returns it, with the text the agent reads. */
function rejection(reason: string) {
	return { id: "q-1", responses: [], rejection: { reason }, text: `User rejected the interview. Do not treat this as approval.\n\nReason: ${reason}` };
}

/** A portal that answers the interview routes, so the tool can be tested over real HTTP. */
function portal(answer: (poll: number) => { status: number; body?: unknown }, attachment: { name?: string; status?: number } = {}, withdrawal = 204, autonomy: { preflight?: boolean; create?: boolean } = {}) {
	const calls: Call[] = [];
	let polls = 0;
	const server = createServer((request, response) => {
		const chunks: Buffer[] = [];
		request.on("data", chunk => chunks.push(chunk as Buffer));
		request.on("end", () => {
			calls.push({ method: request.method ?? "", path: request.url ?? "", headers: request.headers, body: Buffer.concat(chunks).toString("utf8") });
			if (request.method === "GET" && request.url?.split("?")[0] === "/api/questions/autonomy") {
				response.writeHead(200, { "content-type": "application/json" });
				response.end(JSON.stringify({ autonomous: autonomy.preflight ?? false }));
				return;
			}
			if (request.method === "POST" && request.url === "/api/questions") {
				response.writeHead(autonomy.create ? 409 : 200, { "content-type": "application/json" });
				response.end(JSON.stringify(autonomy.create ? { code: "autonomous" } : { id: "q-1" }));
				return;
			}
			if (request.method === "POST" && request.url === "/api/attachments") {
				const status = attachment.status ?? 200;
				response.writeHead(status, { "content-type": "application/json" });
				response.end(JSON.stringify(status === 200 ? { path: `/state/web/attachments/${attachment.name ?? "image.png"}` } : { error: "not an image" }));
				return;
			}
			if (request.method === "DELETE") {
				response.writeHead(withdrawal);
				response.end();
				return;
			}
			if (request.method === "GET" && request.url?.split("?")[0] === "/api/questions/q-1/answer") {
				polls++;
				const result = answer(polls);
				if (result.status === 0) return; // A long poll still waiting on the owner.
				response.writeHead(result.status, { "content-type": "application/json" });
				response.end(result.body === undefined ? "" : JSON.stringify(result.body));
				return;
			}
			response.writeHead(404);
			response.end();
		});
	});
	return { calls, server, polls: () => polls };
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

const questions = JSON.stringify({ title: "Choice", questions: [{ id: "q1", type: "single", question: "Which one?", options: ["A", "B"] }] });
const questionsFile = { title: "Choice", questions: [{ id: "q1", type: "single", question: "Which one?", options: ["A", "B"] }] };

/** The pane the tool reports to the portal. */
function withPane(t: { after: (fn: () => void) => void }, pane = "w1:p1"): void {
	const previous = process.env["HERDR_PANE_ID"];
	process.env["HERDR_PANE_ID"] = pane;
	t.after(() => { if (previous === undefined) delete process.env["HERDR_PANE_ID"]; else process.env["HERDR_PANE_ID"] = previous; });
}

function context(): ExtensionToolContext {
	return { cwd: "/repo", sessionManager: { getSessionId: () => "session-1" } } as unknown as ExtensionToolContext;
}

test("the interview stays in the inbox and returns its deep link without opening a tab", async t => {
	withPane(t, "pane & name");
	const p = portal(poll => poll < 2 ? { status: 204 } : { status: 200, body: ANSWER });
	const port = await listen(p.server); t.after(() => p.server.close());
	const tool = new InterviewTool(new PortalClient(environment(port)));
	let updates = 0;
	const result = await tool.run({ questions }, context(), undefined, update => {
		assert.equal(p.polls(), 0); assert.equal(update.details.status, "started");
		assert.match(update.details.url, /question=q-1&pane=pane%20%26%20name/);
		updates++;
	});
	assert.equal(updates, 1); assert.equal(result.details.status, "completed");
	assert.deepEqual(result.details.responses, ANSWER.responses);
	assert.match(result.content[0]?.type === "text" ? result.content[0].text : "", /Which one\?: B/);
});

test("serve receives interview images, creation and polls without a portal token", async t => {
	withPane(t);
	const directory = mkdtempSync(join(tmpdir(), "dogsled-interview-serve-"));
	const socket = join(directory, "producer.sock");
	const image = join(directory, "image.png");
	writeFileSync(image, Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]));
	const p = portal(() => ({ status: 200, body: ANSWER }));
	await new Promise<void>(resolve => p.server.listen(socket, resolve));
	t.after(async () => {
		await new Promise<void>(resolve => { p.server.closeAllConnections(); p.server.close(() => resolve()); });
		rmSync(directory, { recursive: true, force: true });
	});
	const tool = new InterviewTool(new ServeClient({ DOGSLED_STATE: directory }));
	const form = JSON.stringify({ questions: [{ id: "q1", type: "single", question: "Which?", options: ["A", "B"], media: { type: "image", src: image } }] });
	const result = await tool.run({ questions: form }, context(), undefined);
	assert.equal(result.details.status, "completed");
	assert.deepEqual(p.calls.map(call => [call.method, call.path]), [["GET", "/api/questions/autonomy?pane=w1%3Ap1"], ["POST", "/api/attachments"], ["POST", "/api/questions"], ["GET", "/api/questions/q-1/answer"]]);
	assert.ok(p.calls.every(call => call.headers["authorization"] === undefined));
	assert.equal(JSON.parse(p.calls[2]!.body).questions.questions[0].media.src, "/api/attachments/image.png");
	assert.match(result.details.url, /\?question=q-1&pane=/);
});

test("the interview posts the questions with the bearer token", async t => {
	withPane(t);
	const p = portal(() => ({ status: 200, body: ANSWER }));
	const port = await listen(p.server);
	t.after(() => p.server.close());
	const tool = new InterviewTool(new PortalClient(environment(port)));
	await tool.run({ questions }, context(), undefined);
	const post = p.calls.find(call => call.method === "POST");
	assert.ok(post);
	assert.equal(post.path, "/api/questions");
	assert.equal(post.headers["authorization"], "Bearer secret-token");
	assert.equal(post.headers["origin"], undefined);
	assert.deepEqual(JSON.parse(post.body), { questions: questionsFile, pane: "w1:p1", session: "session-1", cwd: "/repo" });
});

test("the questions are read from a file and posted as the parsed object", async t => {
	const p = portal(() => ({ status: 200, body: ANSWER }));
	const port = await listen(p.server);
	t.after(() => p.server.close());
	const dir = mkdtempSync(join(tmpdir(), "dogsled-questions-"));
	const file = join(dir, "questions.json");
	writeFileSync(file, questions);
	const tool = new InterviewTool(new PortalClient(environment(port)));
	await tool.run({ questions: file }, context(), undefined);
	const post = p.calls.find(call => call.method === "POST");
	assert.ok(post);
	assert.deepEqual(JSON.parse(post.body).questions, questionsFile);
});

test("a questions path is read relative to the working directory", async t => {
	const p = portal(() => ({ status: 200, body: ANSWER }));
	const port = await listen(p.server);
	t.after(() => p.server.close());
	const dir = mkdtempSync(join(tmpdir(), "dogsled-questions-"));
	writeFileSync(join(dir, "questions.json"), questions);
	const tool = new InterviewTool(new PortalClient(environment(port)));
	const ctx = { ...context(), cwd: dir } as unknown as ExtensionToolContext;
	await tool.run({ questions: "questions.json" }, ctx, undefined);
	const post = p.calls.find(call => call.method === "POST");
	assert.ok(post);
	assert.deepEqual(JSON.parse(post.body).questions, questionsFile);
});

test("a broken questions file is an error before any call to the portal", async t => {
	const p = portal(() => ({ status: 200, body: ANSWER }));
	const port = await listen(p.server);
	t.after(() => p.server.close());
	const tool = new InterviewTool(new PortalClient(environment(port)));
	await assert.rejects(() => tool.run({ questions: "/repo/missing-questions.json" }, context(), undefined), /Questions file not found/);
	await assert.rejects(() => tool.run({ questions: "{not json" }, context(), undefined), /Invalid questions JSON/);
	assert.equal(p.calls.length, 0);
});

test("an answer in another shape is an error that names the shape it expected", async t => {
	const p = portal(() => ({ status: 200, body: { answers: [{ id: "q1", value: "A" }] } }));
	const port = await listen(p.server);
	t.after(() => p.server.close());
	const tool = new InterviewTool(new PortalClient(environment(port)));
	await assert.rejects(() => tool.run({ questions }, context(), undefined), /unexpected answer shape/);
});

test("the agent reads the outcome text that dogsled wrote", async t => {
	const p = portal(() => ({ status: 200, body: { id: "q-1", responses: [{ id: "q1", value: "A" }], text: "User completed the interview form.\n\nAnswered responses:\n- Which one?: A" } }));
	const port = await listen(p.server);
	t.after(() => p.server.close());
	const tool = new InterviewTool(new PortalClient(environment(port)));
	const result = await tool.run({ questions }, context(), undefined);
	assert.equal(result.details.responses[0]?.value, "A");
	const text = result.content[0]?.type === "text" ? result.content[0].text : "";
	assert.match(text, /Which one\?: A/);
});

test("an aborted interview withdraws its form", async t => {
	const p = portal(() => ({ status: 204 }));
	const port = await listen(p.server);
	t.after(() => p.server.close());
	const tool = new InterviewTool(new PortalClient(environment(port)));
	const controller = new AbortController();
	const promise = tool.run({ questions }, context(), controller.signal);
	await new Promise(resolve => setTimeout(resolve, 50));
	controller.abort();
	const result = await promise;
	assert.equal(result.details.status, "aborted");
	assert.ok(p.calls.some(call => call.method === "DELETE" && call.path === "/api/questions/q-1"), JSON.stringify(p.calls));
});

test("a serve restart during the long poll keeps the interview waiting for its answer", async t => {
	const directory = mkdtempSync(join(tmpdir(), "dogsled-interview-restart-"));
	const socket = join(directory, "producer.sock");
	const p = portal(poll => {
		if (poll === 1) {
			// Serve stops while the poll waits, and a new serve binds the socket later.
			setImmediate(() => {
				p.server.closeAllConnections();
				p.server.close(() => { setTimeout(() => p.server.listen(socket), 700); });
			});
			return { status: 0 };
		}
		// The next serve stops gracefully once before the owner's answer is read.
		return poll === 2 ? { status: 503 } : { status: 200, body: ANSWER };
	});
	await new Promise<void>(resolve => p.server.listen(socket, resolve));
	t.after(async () => {
		await new Promise<void>(resolve => { p.server.closeAllConnections(); p.server.close(() => resolve()); });
		rmSync(directory, { recursive: true, force: true });
	});
	const tool = new InterviewTool(new ServeClient({ DOGSLED_STATE: directory }));
	const result = await tool.run({ questions }, context(), undefined);
	assert.equal(result.details.status, "completed");
	assert.deepEqual(result.details.responses, ANSWER.responses);
	assert.equal(p.polls(), 3);
	assert.ok(p.calls.every(call => call.method !== "DELETE"), JSON.stringify(p.calls));
});

test("a refused autonomous form returns normally and is not withdrawn", async t => {
	const p = portal(() => ({ status: 500 }), {}, 204, { create: true });
	const port = await listen(p.server);
	t.after(() => p.server.close());
	const tool = new InterviewTool(new PortalClient(environment(port)));
	const result = await tool.run({ questions }, context(), undefined);
	assert.equal(result.details.status, "autonomous");
	assert.equal(result.details.url, "");
	assert.deepEqual(p.calls.map(call => [call.method, call.path]), [["POST", "/api/questions"]]);
});

test("a released autonomous form returns normally and is not withdrawn", async t => {
	const p = portal(() => ({ status: 200, body: { id: "q-1", released: true } }));
	const port = await listen(p.server);
	t.after(() => p.server.close());
	const tool = new InterviewTool(new PortalClient(environment(port)));
	const result = await tool.run({ questions }, context(), undefined);
	assert.equal(result.details.status, "autonomous");
	assert.equal(result.details.url, "");
	assert.deepEqual(p.calls.map(call => [call.method, call.path]), [["POST", "/api/questions"], ["GET", "/api/questions/q-1/answer"]]);
});

test("a dismissed form returns without an answer or withdrawal", async t => {
	const p = portal(() => ({ status: 200, body: DISMISSED }));
	const port = await listen(p.server);
	t.after(() => p.server.close());
	const tool = new InterviewTool(new PortalClient(environment(port)));
	const result = await tool.run({ questions }, context(), undefined);
	assert.deepEqual(result.details, { status: "dismissed", responses: [], url: "" });
	assert.deepEqual(result.content, [{ type: "text", text: "The owner dismissed this interview without an answer. Do not ask it again." }]);
	assert.deepEqual(p.calls.map(call => call.method), ["POST", "GET"]);
});

test("a dismissed background form settles without messaging the agent", async t => {
	const p = portal(() => ({ status: 200, body: DISMISSED }));
	const port = await listen(p.server);
	t.after(() => p.server.close());
	const delivered: string[] = [];
	const tool = new InterviewTool(new PortalClient(environment(port)), text => { delivered.push(text); });
	const result = await tool.run({ questions, async: true }, context(), undefined);
	assert.equal(result.details.status, "started");
	await until(() => p.polls() === 1);
	// Let the background delivery run before closing, which also suppresses messages.
	await new Promise(resolve => setTimeout(resolve, 100));
	await tool.close();
	assert.deepEqual(delivered, []);
	assert.deepEqual(p.calls.map(call => call.method), ["POST", "GET"]);
});

test("a withdrawn form ends gracefully", async t => {
	const p = portal(() => ({ status: 410 }));
	const port = await listen(p.server);
	t.after(() => p.server.close());
	const tool = new InterviewTool(new PortalClient(environment(port)));
	assert.equal((await tool.run({ questions }, context(), undefined)).details.status, "cancelled");
});

test("an async interview stays in the inbox and delivers once", async t => {
	withPane(t);
	const p = portal(() => ({ status: 200, body: ANSWER }));
	const port = await listen(p.server); t.after(() => p.server.close());
	const delivered: string[] = [];
	const tool = new InterviewTool(new PortalClient(environment(port)), text => { delivered.push(text); });
	t.after(() => tool.close());
	const result = await tool.run({ questions, async: true }, context(), undefined);
	assert.equal(result.details.status, "started");
	assert.match(result.content[0]?.type === "text" ? result.content[0].text : "", /keep working and do not poll/);
	await until(() => delivered.length === 1);
	assert.match(delivered[0] ?? "", /Interview q-1 completed/);
	assert.match(delivered[0] ?? "", /Which one\?: B/);
});

async function until(condition: () => boolean): Promise<void> {
	const deadline = Date.now() + 5_000;
	while (!condition() && Date.now() < deadline) await new Promise(resolve => setTimeout(resolve, 10));
	assert.ok(condition(), "the background operation completed");
}

for (const async of [false, true]) test(`an unreachable serve reports the problem without a fallback (async=${async})`, async t => {
	const dir = mkdtempSync(join(tmpdir(), "dogsled-no-fallback-"));
	t.after(() => rmSync(dir, { recursive: true, force: true }));
	const calls = join(dir, "launched");
	for (const name of ["dogsled", "open", "xdg-open"]) {
		writeFileSync(join(dir, name), `#!${process.execPath}\nrequire('node:fs').writeFileSync(${JSON.stringify(calls)}, 'launched');`, { mode: 0o755 });
	}
	const tool = new InterviewTool(new ServeClient({ PATH: dir, DOGSLED_STATE: dir }));
	await assert.rejects(() => tool.run({ questions, async }, context(), undefined), /dogsled serve is not running/);
	assert.equal(existsSync(calls), false);
});

for (const async of [false, true]) test(`rejection preserves the owner's reason (async=${async})`, async t => {
	const p = portal(() => ({ status: 200, body: rejection("Neither. Use Dioxus.") }));
	const port = await listen(p.server); t.after(() => p.server.close());
	const delivered: string[] = [];
	const tool = new InterviewTool(new PortalClient(environment(port)), text => { delivered.push(text); });
	const result = await tool.run({ questions, async }, context(), undefined);
	if (async) { await until(() => delivered.length === 1); assert.match(delivered[0] ?? "", /Neither. Use Dioxus./); }
	else { assert.equal(result.details.status, "rejected"); assert.equal(result.details.reason, "Neither. Use Dioxus."); assert.deepEqual(result.details.responses, []); }
});

test("an explicit timeout interrupts a long poll and withdraws the unanswered form", { timeout: 5_000 }, async t => {
	const p = portal(() => ({ status: 0 }));
	const port = await listen(p.server); t.after(() => p.server.close());
	const tool = new InterviewTool(new PortalClient(environment(port)));
	const result = await tool.run({ questions, timeout: 1 }, context(), undefined);
	assert.equal(result.details.status, "timeout");
	assert.ok(p.calls.some(call => call.method === "DELETE"));
});

for (const [status, saved] of [["completed", ANSWER], ["rejected", rejection("Dioxus")], ["dismissed", DISMISSED]] as const) test(`cancellation preserves a racing ${status} interview`, async t => {
	let ready = false;
	const p = portal(() => ready ? { status: 200, body: saved } : { status: 204 }, {}, 409);
	const port = await listen(p.server); t.after(() => p.server.close());
	const controller = new AbortController();
	const tool = new InterviewTool(new PortalClient(environment(port)));
	const result = tool.run({ questions }, context(), controller.signal);
	await until(() => p.polls() > 0);
	ready = true;
	controller.abort();
	const outcome = await result;
	assert.equal(outcome.details.status, status);
	if (status === "rejected") assert.equal(outcome.details.reason, "Dioxus");
	else assert.deepEqual(outcome.details.responses, status === "completed" ? ANSWER.responses : []);
});

test("the default interview remains answerable after ten minutes", async t => {
	t.mock.timers.enable({ apis: ["Date"], now: 0 });
	const p = portal(poll => {
		if (poll === 1) { t.mock.timers.tick(601_000); return { status: 204 }; }
		return { status: 200, body: ANSWER };
	});
	const port = await listen(p.server); t.after(() => p.server.close());
	const tool = new InterviewTool(new PortalClient(environment(port)));
	assert.equal((await tool.run({ questions }, context(), undefined)).details.status, "completed");
	assert.equal(p.calls.some(call => call.method === "DELETE"), false);
});

test("closing a session withdraws background questions without messaging its replacement", async t => {
	const p = portal(() => ({ status: 204 }));
	const port = await listen(p.server); t.after(() => p.server.close());
	const delivered: string[] = [];
	const tool = new InterviewTool(new PortalClient(environment(port)), text => { delivered.push(text); });
	await tool.run({ questions, async: true }, context(), undefined);
	await tool.close();
	assert.ok(p.calls.some(call => call.method === "DELETE"));
	assert.deepEqual(delivered, []);
});

for (const busy of [false, true]) for (const rejected of [false, true]) test(`the real Pi runtime receives ${rejected ? "rejection" : "answers"} while ${busy ? "busy" : "idle"}`, async t => {
	let ready = false;
	const outcome = rejected ? rejection("Use Dioxus instead.") : ANSWER;
	const p = portal(() => ready ? { status: 200, body: outcome } : { status: 204 });
	const port = await listen(p.server);
	const manager = SessionManager.inMemory("/checkout");
	const settings = SettingsManager.inMemory({ compaction: { enabled: false }, retry: { enabled: false } });
	let holdStarted!: () => void;
	const holding = new Promise<void>(resolve => { holdStarted = resolve; });
	let releaseHold!: () => void;
	const release = new Promise<void>(resolve => { releaseHold = resolve; });
	let tool: InterviewTool | undefined;
	const extension: ExtensionFactory = pi => {
		tool = registerInterview(pi, new PortalClient(environment(port)));
		pi.registerTool({ name: "hold", label: "Hold", description: "Hold the test run", parameters: { type: "object", properties: {} } as ToolDefinition["parameters"],
			async execute() { holdStarted(); await release; return { content: [{ type: "text", text: "released" }], details: undefined }; }
		});
	};
	const loader = new DefaultResourceLoader({ cwd: "/checkout", agentDir: "/nonexistent/dogsled-test", eventBus: createEventBus(), extensionFactories: [extension],
		noContextFiles: true, noExtensions: true, noPromptTemplates: true, noSkills: true, noThemes: true, settingsManager: settings });
	const models = await ModelRuntime.create({ credentials: new InMemoryCredentialStore(), modelsStore: new InMemoryModelsStore(), modelsPath: null, refreshOnCreate: false });
	const faux = fauxProvider({ tokensPerSecond: 0 }); models.registerNativeProvider(faux.provider);
	await loader.reload();
	const { session } = await createAgentSession({ cwd: "/checkout", modelRuntime: models, model: faux.getModel(), sessionManager: manager, settingsManager: settings, resourceLoader: loader, thinkingLevel: "off" });
	t.after(async () => { releaseHold(); await tool?.close(); session.dispose(); p.server.closeAllConnections(); p.server.close(); });
	await session.bindExtensions({});
	faux.setResponses([
		fauxAssistantMessage(fauxToolCall("interview", { questions, async: true })),
		busy ? fauxAssistantMessage(fauxToolCall("hold", {})) : fauxAssistantMessage("Waiting"),
		fauxAssistantMessage("Received"),
	]);
	const running = session.prompt("Ask the test interview");
	if (busy) await holding; else await running;
	ready = true;
	// The message must queue while the original tool is still running.
	if (busy) await until(() => session.pendingMessageCount > 0);
	releaseHold();
	await running;
	const delivered = () => manager.getBranch().filter(entry => entry.type === "message" && entry.message.role === "user")
		.some(entry => JSON.stringify(entry).includes(rejected ? "Use Dioxus instead." : "Interview q-1 completed"));
	await until(delivered);
	assert.ok(delivered());
});

test("the questions come from inline JSON or from a file", () => {
	const inline = loadQuestions(questions, "/repo");
	assert.deepEqual(inline, questionsFile);
	const dir = mkdtempSync(join(tmpdir(), "dogsled-questions-"));
	const file = join(dir, "questions.json");
	writeFileSync(file, questions);
	assert.deepEqual(loadQuestions(file, "/repo"), inline);
	assert.deepEqual(loadQuestions(join(dir, "questions.json"), "/repo"), inline);
});

/** A form with one image whose source names a file on the agent's host. */
function mediaQuestions(src: string): string {
	return JSON.stringify({
		title: "Media",
		questions: [{ id: "q1", type: "info", question: "Look", media: { type: "image", src, alt: "A" } }],
	});
}

test("autonomy preflight refuses an image form before uploading anything", async t => {
	withPane(t);
	const p = portal(() => ({ status: 500 }), {}, 204, { preflight: true });
	const port = await listen(p.server);
	t.after(() => p.server.close());
	const directory = mkdtempSync(join(tmpdir(), "dogsled-media-autonomous-"));
	t.after(() => rmSync(directory, { recursive: true, force: true }));
	const image = join(directory, "shot.png");
	writeFileSync(image, "PNG-BYTES");
	const tool = new InterviewTool(new PortalClient(environment(port)));
	const result = await tool.run({ questions: mediaQuestions(image) }, context(), undefined);
	assert.equal(result.details.status, "autonomous");
	assert.deepEqual(p.calls.map(call => [call.method, call.path]), [["GET", "/api/questions/autonomy?pane=w1%3Ap1"]]);
});

test("a local image is uploaded to the portal and its source becomes the portal URL", async t => {
	const p = portal(() => ({ status: 200, body: ANSWER }), { name: "shot.png" });
	const port = await listen(p.server);
	t.after(() => p.server.close());
	const dir = mkdtempSync(join(tmpdir(), "dogsled-media-"));
	const file = join(dir, "shot.png");
	writeFileSync(file, "PNG-BYTES");
	const tool = new InterviewTool(new PortalClient(environment(port)));
	await tool.run({ questions: mediaQuestions(file) }, context(), undefined);
	const upload = p.calls.find(call => call.method === "POST" && call.path === "/api/attachments");
	assert.ok(upload, "the image was uploaded");
	assert.equal(upload.body, "PNG-BYTES");
	assert.equal(upload.headers["authorization"], "Bearer secret-token");
	const post = p.calls.find(call => call.method === "POST" && call.path === "/api/questions");
	assert.ok(post);
	const body = JSON.parse(post.body);
	assert.equal(body.questions.questions[0].media.src, "/api/attachments/shot.png");
	assert.equal(body.questions.questions[0].media.alt, "A");
});

test("an image the browser can already load is left alone", async t => {
	const p = portal(() => ({ status: 200, body: ANSWER }));
	const port = await listen(p.server);
	t.after(() => p.server.close());
	const tool = new InterviewTool(new PortalClient(environment(port)));
	await tool.run({ questions: mediaQuestions("https://example.test/shot.png") }, context(), undefined);
	assert.equal(p.calls.some(call => call.path === "/api/attachments"), false, "nothing was uploaded");
	const post = p.calls.find(call => call.method === "POST" && call.path === "/api/questions");
	assert.ok(post);
	assert.equal(JSON.parse(post.body).questions.questions[0].media.src, "https://example.test/shot.png");
});

test("a missing image is an error that names the path", async t => {
	const p = portal(() => ({ status: 200, body: ANSWER }));
	const port = await listen(p.server);
	t.after(() => p.server.close());
	const tool = new InterviewTool(new PortalClient(environment(port)));
	const missing = join(mkdtempSync(join(tmpdir(), "dogsled-media-")), "gone.png");
	await assert.rejects(() => tool.run({ questions: mediaQuestions(missing) }, context(), undefined), new RegExp(`Image not found: ${missing.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}`));
	assert.equal(p.calls.some(call => call.method === "POST" && call.path === "/api/questions"), false, "the form was never posted");
});

test("a portal that refuses the image is an error that names the file", async t => {
	const p = portal(() => ({ status: 200, body: ANSWER }), { status: 415 });
	const port = await listen(p.server);
	t.after(() => p.server.close());
	const dir = mkdtempSync(join(tmpdir(), "dogsled-media-"));
	const file = join(dir, "shot.png");
	writeFileSync(file, "NOT-AN-IMAGE");
	const tool = new InterviewTool(new PortalClient(environment(port)));
	await assert.rejects(() => tool.run({ questions: mediaQuestions(file) }, context(), undefined), /Cannot use the image/);
});

test("a missing portal reports its status before reading a local image", async t => {
	const dir = mkdtempSync(join(tmpdir(), "dogsled-offline-image-"));
	t.after(() => rmSync(dir, { recursive: true, force: true }));
	const tool = new InterviewTool(new PortalClient({ DOGSLED_STATE: dir }));
	await assert.rejects(() => tool.run({ questions: mediaQuestions(join(dir, "missing.png")) }, context(), undefined), /dogsled web is not running/);
});
