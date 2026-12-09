import { createServer as createHttpServer } from "node:http";
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { EventEmitter } from "node:events";
import { subscribe, unsubscribe } from "node:diagnostics_channel";
import type { ChildProcess } from "node:child_process";
import { createServer } from "node:net";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { SessionManager, type ExtensionAPI } from "@earendil-works/pi-coding-agent";
import { appendFileSync, existsSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import dogsled, { VERSION, versionMismatch } from "./index.ts";

// Todo publication uses stdin through the real process API, not ExtensionAPI.exec. The board
// subscription is a real process too: it follows the rig's frames file, as serve's stream would.
const publicationDirectory = mkdtempSync(join(tmpdir(), "dogsled-publisher-"));
const previousBinary = process.env["DOGSLED_BIN"];
const previousFrames = process.env["DOGSLED_FRAMES"];
const publicationBinary = join(publicationDirectory, "dogsled");
writeFileSync(publicationBinary, `#!/bin/sh
if [ "$1" = board ] && [ "$2" = --watch ]; then
  printf '%s\\n' "$*" >> "$DOGSLED_FRAMES.log"
  if [ -e "$DOGSLED_FRAMES.failure" ]; then cat "$DOGSLED_FRAMES" "$DOGSLED_FRAMES.failure"; exit 2; fi
  if [ -e "$DOGSLED_FRAMES.exit" ]; then cat "$DOGSLED_FRAMES"; echo "observation unavailable: publisher stopped" >&2; exit 3; fi
  exec tail -n +1 -f "$DOGSLED_FRAMES"
fi
cat >/dev/null
`, { mode: 0o700 });
process.env["DOGSLED_BIN"] = publicationBinary;
const watchers: { child: ChildProcess; frames: string | undefined; closed: Promise<void> }[] = [];
const trackWatcher = (message: unknown) => {
	const { process: child } = message as { process: ChildProcess };
	const frames = process.env["DOGSLED_FRAMES"];
	const closed = new Promise<void>(resolve => { child.once("close", () => resolve()); });
	child.once("spawn", () => {
		if (child.spawnfile === publicationBinary && child.spawnargs[1] === "board" && child.spawnargs[2] === "--watch") {
			watchers.push({ child, frames, closed });
		}
	});
};
subscribe("child_process", trackWatcher);
after(async () => {
	unsubscribe("child_process", trackWatcher);
	const leaked = watchers.filter(({ child }) => child.exitCode === null && child.signalCode === null);
	// A failed test must report its leak, but must not leave it behind either.
	for (const { child } of leaked) child.kill();
	await Promise.all(watchers.map(watcher => watcher.closed));
	if (previousBinary === undefined) delete process.env["DOGSLED_BIN"];
	else process.env["DOGSLED_BIN"] = previousBinary;
	if (previousFrames === undefined) delete process.env["DOGSLED_FRAMES"];
	else process.env["DOGSLED_FRAMES"] = previousFrames;
	rmSync(publicationDirectory, { recursive: true, force: true });
	assert.deepEqual(leaked.map(({ child, frames }) => ({ pid: child.pid, frames })), [], "board watchers survived session shutdown");
});
let rigs = 0;

type Handler = (event: any, ctx: any) => Promise<any> | void;
const plain = { fg: (_c: string, t: string) => t, bold: (t: string) => t, bg: (_c: string, t: string) => t };

function rig() {
	const handlers = new Map<string, Handler[]>();
	const manager = SessionManager.inMemory(process.cwd(), { id: "session" });
	const calls: string[][] = [];
	const widgets: any[] = [];
	const notices: unknown[] = [];
	const servers: unknown[] = [];
	const commands = new Map<string, any>();
	const shortcuts = new Map<string, any>();
	const renderers = new Map<string, any>();
	const tools = new Map<string, any>();
	const sent: any[] = [];
	const receipts: { customType: string; data: unknown }[] = [];
	const userMessages: string[] = [];
	let code = 0;
	let context = "local service: up · agents 0\n";
	let gate = "";
	let missing = false;
	let sessionRunning = false;
	const frames = join(publicationDirectory, `frames-${rigs++}`);
	writeFileSync(frames, "");
	process.env["DOGSLED_FRAMES"] = frames;
	let revision = 0;
	let opened: unknown = { pane_id: "w1:p2", terminal_id: "term-board" };
	let version = `dogsled ${VERSION}\n`;
	const events = new EventEmitter();
	const api = {
		events: { emit: (name: string, data: unknown) => { events.emit(name, data); }, on: (name: string, fn: (data: unknown) => void) => { events.on(name, fn); return () => { events.off(name, fn); }; } },
		on(event: string, fn: Handler) {
			const registered = handlers.get(event) ?? [];
			registered.push(fn);
			handlers.set(event, registered);
		},
		registerFlag() {},
		getFlag() { return undefined; },
		registerMcpServer(name: string, config: unknown) { servers.push([name, config]); },
		registerCommand(name: string, options: unknown) { commands.set(name, options); },
		registerShortcut(key: string, options: unknown) { shortcuts.set(key, options); },
		registerMessageRenderer(type: string, fn: unknown) { renderers.set(type, fn); },
		appendEntry(customType: string, data: unknown) { receipts.push({ customType, data }); manager.appendCustomEntry(customType, data); },
		getAllTools() { return [...tools.keys()].map(name => ({ name, sourceInfo: { path: realpathSync(new URL("./index.ts", import.meta.url)) } })); },
		registerTool(tool: unknown) { tools.set((tool as { name: string }).name, tool); },
		sendUserMessage(content: string) { userMessages.push(content); },
		sendMessage(message: unknown, options: unknown) { sent.push([message, options]); },
		async exec(binary: string, args: string[], options?: { timeout: number }) {
			calls.push([binary, ...args]);
			if (missing) throw new Error("ENOENT");
			if (args[0] === "hook") assert.equal(options?.timeout, 6_000);
			const stdout = args[0] === "hook" ? (args[1] === "gate" ? gate : context)
				: args[0] === "board" && args.includes("--open") ? JSON.stringify(opened)
				: args[1] === "claim" ? "[]"
				: args[1] === "path" ? JSON.stringify({ dir: "/nonexistent-dogsled-inbox", file: "t.json" })
				: args[0] === "unit" && ["prepared", "settlements"].includes(args[1] ?? "") ? "[]"
				: args[0] === "items" ? '{"items":[]}'
				: args[0] === "ps" || args[0] === "machine" ? '[]'
				: args[0] === "--version" ? version
				: "{}";
			return { code, stdout, stderr: "failure", killed: false };
		},
	};
	dogsled(api as unknown as ExtensionAPI);
	let drawn: () => void = () => {};
	const components = new Map<string, any>();
	const ctx = { mode: "tui", hasUI: true, cwd: process.cwd(), sessionManager: manager, isIdle: () => true, ui: { theme: plain,
		setWidget: (...args: any[]) => {
			// This fixture observes the board, not the independent pi-todo widget.
			if (args[0] !== "dogsled") { drawn(); return; }
			components.get(args[0])?.dispose?.();
			widgets.push(args);
			const component = typeof args[1] === "function" ? args[1]({ terminal: { rows: 24 }, requestRender() { drawn(); } }, plain) : undefined;
			components.set(args[0], component);
			component?.render(100);
			drawn();
		}, notify: (...args: unknown[]) => { notices.push(args); drawn(); } } };
	/** Resolves at the next widget or notice: the end of a timer refresh. */
	const next = () => new Promise<void>(resolve => { drawn = () => { drawn = () => {}; resolve(); }; });
	/** Resolves once `check` holds after a widget or notice; frames arrive from another process. */
	const until = (check: () => boolean) => new Promise<void>(resolve => {
		const poll = () => { if (check()) { drawn = () => {}; resolve(); } else drawn = poll; };
		poll();
	});
	const frame = (line: unknown) => appendFileSync(frames, `${JSON.stringify(line)}\n`);
	return { calls, widgets, notices, servers, commands, shortcuts, renderers, tools, sent, receipts, userMessages, ctx, next, until,
		/** Every `dogsled board --watch` this rig started. */
		subscriptions: () => existsSync(`${frames}.log`) ? readFileSync(`${frames}.log`, "utf8").split("\n").filter(Boolean) : [],
		/** Make the next subscriptions end after the frames so far, as a stopped serve does. */
		publisherStops: (stopped: boolean) => { if (stopped) writeFileSync(`${frames}.exit`, ""); else rmSync(`${frames}.exit`, { force: true }); },
		publisherFails: (error: string | undefined) => {
			if (error === undefined) rmSync(`${frames}.failure`, { force: true });
			else writeFileSync(`${frames}.failure`, `${JSON.stringify({ error, deadline: false })}\n`);
		},
		unavailable: (error: string) => frame({ revision: ++revision, error }),
		showsBoard: () => typeof widgets.at(-1)?.[1] === "function",
		widget() { return components.get("dogsled"); },
		gate: (text: string) => { gate = text; },
		context: (text: string) => { context = text; }, missing: () => { missing = true; }, fail: () => { code = 2; }, recover: () => { code = 0; }, board: (value: unknown) => frame({ revision: ++revision, board: value, history: { jobs: [], hosts: [] } }), opened: (value: unknown) => { opened = value; }, version: (text: string) => { version = text; },
		async invoke(name: string, event: any = {}) {
			if (name === "session_shutdown" && !sessionRunning) return;
			if (name === "session_start") sessionRunning = true;
			const registered = handlers.get(name); assert.ok(registered, name);
			let current = name === "agent_before_settle" ? { entries: [], continue: false, ...event } : event;
			let result: any;
			for (const handler of registered) {
				const next = await handler(current, ctx);
				if (next && Object.keys(next).length) {
					result = next;
					if (name === "tool_call" && next.block) return next;
					if (name === "agent_before_settle") current = { ...current, ...next };
				}
			}
			if (name === "session_shutdown") {
				sessionRunning = false;
				// kill() sends a signal; wait for those children to close before the file's leak check.
				await Promise.all(watchers.filter(watcher => watcher.frames === frames && watcher.child.killed).map(watcher => watcher.closed));
			}
			return result;
		} };
}

test("the registered interview tool uses the session host producer socket", async t => {
	withPane(t);
	const directory = mkdtempSync(join(tmpdir(), "dogsled-index-interview-"));
	const previous = process.env["DOGSLED_STATE"];
	process.env["DOGSLED_STATE"] = directory;
	const paths: string[] = [];
	const server = createHttpServer((request, response) => {
		request.resume();
		request.on("end", () => {
			assert.equal(request.headers["authorization"], undefined);
			paths.push(request.url ?? "");
			response.setHeader("content-type", "application/json");
			response.end(JSON.stringify(request.method === "POST" ? { id: "q-index" } : { id: "q-index", responses: [], text: "User completed the interview form.\n\nAnswered responses:\n(none)" }));
		});
	});
	await new Promise<void>(resolve => server.listen(join(directory, "producer.sock"), resolve));
	t.after(async () => {
		if (previous === undefined) delete process.env["DOGSLED_STATE"]; else process.env["DOGSLED_STATE"] = previous;
		await new Promise<void>(resolve => { server.closeAllConnections(); server.close(() => resolve()); });
		rmSync(directory, { recursive: true, force: true });
	});
	const r = rig();
	const tool = r.tools.get("interview");
	const result = await tool.execute("interview", { questions: JSON.stringify({ questions: [] }) }, undefined, undefined, r.ctx);
	assert.equal(result.details.status, "completed");
	assert.deepEqual(paths, ["/api/questions", "/api/questions/q-index/answer"]);
});

test("the extension publishes real activity to its host's serve over the producer socket, with native evidence", async t => {
	withPane(t);
	const state = mkdtempSync(join(tmpdir(), "dogsled-activity-"));
	const sessionFile = join(state, "session.jsonl");
	writeFileSync(sessionFile, '{"type":"session","id":"session"}\n');
	// No portal runs on this host: there is no token, and nothing listens on the portal port.
	const previous = process.env["DOGSLED_STATE"];
	process.env["DOGSLED_STATE"] = state;
	let first!: () => void;
	let thinking!: () => void;
	let tool!: () => void;
	let closed!: () => void;
	const firstPublication = new Promise<void>(resolve => { first = resolve; });
	const thinkingPublication = new Promise<void>(resolve => { thinking = resolve; });
	const toolPublication = new Promise<void>(resolve => { tool = resolve; });
	const closure = new Promise<void>(resolve => { closed = resolve; });
	const publications: any[] = [];
	t.mock.method(globalThis, "fetch", async () => { throw new Error("activity must not use the portal"); });
	const serve = createHttpServer((request, response) => {
		const chunks: Buffer[] = [];
		request.on("data", (chunk: Buffer) => chunks.push(chunk));
		request.on("end", () => {
			const reply = (value: unknown) => { response.setHeader("content-type", "application/json"); response.end(JSON.stringify(value)); };
			try {
				assert.match(String(request.url), /^\/api\/agents\/local\/w1%3Ap1\/activity(?:\/producer)?$/);
				assert.equal(request.headers["authorization"], undefined);
				if (request.method === "GET") { reply({ version: 1, pane: "w1:p1", epoch: "serve", producer: { generation: 0 } }); return; }
				const body = JSON.parse(Buffer.concat(chunks).toString("utf8"));
				if (request.method === "POST") assert.deepEqual(body.evidence, { session_file: sessionFile, session_id: "session" });
				else {
					publications.push(body.payload);
					if (body.payload.state?.phase === "idle") first();
					if (body.payload.state?.phase === "thinking") thinking();
					if (body.payload.state?.phase === "tool_running") tool();
					if (body.payload.kind === "closed") closed();
				}
				reply({ version: 1, pane: "w1:p1", epoch: "serve", generation: 1,
					producer_id: body.producer_id, session: "native-key", sequence: body.sequence ?? 0, heartbeat_ms: 5000, ttl_ms: 15000 });
			} catch (error) {
				response.statusCode = 500;
				response.end(String(error));
			}
		});
	});
	await new Promise<void>(resolve => serve.listen(join(state, "producer.sock"), resolve));
	t.after(async () => {
		await new Promise<void>(resolve => { serve.closeAllConnections(); serve.close(() => resolve()); });
		if (previous === undefined) delete process.env["DOGSLED_STATE"]; else process.env["DOGSLED_STATE"] = previous;
		rmSync(state, { recursive: true, force: true });
	});
	const r = rig();
	t.after(() => r.invoke("session_shutdown"));
	t.mock.method(r.ctx.sessionManager, "getSessionFile", () => sessionFile);
	await r.invoke("session_start");
	await firstPublication;
	await r.invoke("agent_start");
	await r.invoke("message_update", { message: { role: "assistant" }, assistantMessageEvent: {
		type: "thinking_delta", contentIndex: 0, delta: "recorded reasoning that reaches the portal",
	} });
	await thinkingPublication;
	await r.invoke("tool_execution_start", { toolCallId: "call", toolName: "bash",
		args: { command: "界".repeat(200) + "\n!" } });
	await toolPublication;
	const call = publications.find(payload => payload.state?.phase === "tool_running")?.state.active_tools[0].call;
	assert.equal(call, "界".repeat(170) + "\n!");
	assert.equal(Buffer.byteLength(call), 512);
	await r.invoke("session_shutdown");
	await closure;
	assert.equal(publications.find(payload => payload.state?.phase === "thinking")?.state.reasoning,
		"recorded reasoning that reaches the portal");
	assert.deepEqual(publications.at(-1), { kind: "closed" });
});

function withPane(t: { after: (fn: () => void) => void }) {
	const herdr = process.env["HERDR_ENV"];
	delete process.env["HERDR_ENV"];
	t.after(() => { if (herdr === undefined) delete process.env["HERDR_ENV"]; else process.env["HERDR_ENV"] = herdr; });
	const previous = process.env["HERDR_PANE_ID"];
	process.env["HERDR_PANE_ID"] = "w1:p1";
	t.after(() => { if (previous === undefined) delete process.env["HERDR_PANE_ID"]; else process.env["HERDR_PANE_ID"] = previous; });
}

test("successful claim and accept tools append audit receipts without task operations", async () => {
	const r = rig();
	for (const [kind, receipt] of [
		["claim", { kind: "claim", item: "r-1", outcome: "claimed", claimId: "claim-1", revision: 1, custodianPane: "w1:p1" }],
		["accept", { kind: "accept", item: "r-1", claimId: "claim-1", revision: 1, resultId: "res-1", reviewId: "review-1", applied: true }],
	] as const) {
		const event = { toolName: `mcp__dogsled__${kind}`, toolCallId: `call-${kind}`, content: [{ type: "text", text: JSON.stringify(receipt) }], isError: false, input: {} };
		assert.equal(await r.invoke("tool_result", event), undefined);
		assert.deepEqual(r.receipts.at(-1), { customType: "dogsled.custody.v1", data: receipt });
	}
	assert.equal(r.receipts.length, 2);
	assert.deepEqual(r.calls, []);
	assert.deepEqual(r.sent, []);
	assert.deepEqual(r.userMessages, []);
});

test("custody audit ignores refusals, unrelated tools, and malformed receipts", async () => {
	const r = rig();
	for (const patch of [
		{ isError: true },
		{ toolName: "mcp__dogsled__status" },
		{ content: [{ type: "text", text: "not JSON" }] },
		{ content: [{ type: "text", text: JSON.stringify({ kind: "accept", item: "r-1" }) }] },
		{ content: [{ type: "text", text: JSON.stringify({ error: "refused" }) }] },
	]) {
		await r.invoke("tool_result", { toolName: "mcp__dogsled__claim", toolCallId: "c", isError: false, input: {}, content: [{ type: "text", text: JSON.stringify({ kind: "claim", item: "r-1", outcome: "held", revision: 1 }) }], ...patch });
	}
	assert.deepEqual(r.receipts, []);
	assert.deepEqual(r.calls, []);
});

test("Herdr owns the display: requests the side split and never sets a widget", async t => {
	withPane(t);
	const dir = await mkdtemp(join(tmpdir(), "dogsled-side-"));
	const socket = join(dir, "herdr.sock");
	const server = createServer(client => client.end());
	await new Promise<void>(resolve => server.listen(socket, resolve));
	const previous = process.env["HERDR_SOCKET_PATH"];
	process.env["HERDR_ENV"] = "1";
	process.env["HERDR_SOCKET_PATH"] = socket;
	t.after(async () => {
		if (previous === undefined) delete process.env["HERDR_SOCKET_PATH"]; else process.env["HERDR_SOCKET_PATH"] = previous;
		await new Promise<void>((resolve, reject) => server.close(error => error ? reject(error) : resolve()));
		await rm(dir, { recursive: true, force: true });
	});
	const r = rig();
	t.after(() => r.invoke("session_shutdown"));
	await r.invoke("session_start");
	assert.ok(r.calls.some(call => call.slice(1).join(" ") === "board --open --owner w1:p1 --json"));
	assert.equal(r.widgets.filter(([key]) => key === "dogsled").length, 0);
	assert.ok(r.commands.has("dogsled"));
	await r.commands.get("work").handler("", r.ctx);
	assert.equal(r.widgets.filter(([key]) => key === "dogsled").length, 0);
	await r.invoke("session_shutdown");
	assert.equal(r.widgets.filter(([key]) => key === "dogsled").length, 0);
});

test("a Dogsled-launched child under Herdr keeps the widget: the board belongs to its parent", async t => {
	withPane(t);
	const dir = await mkdtemp(join(tmpdir(), "dogsled-child-"));
	const socket = join(dir, "herdr.sock");
	const server = createServer(client => client.end());
	await new Promise<void>(resolve => server.listen(socket, resolve));
	const previous = process.env["HERDR_SOCKET_PATH"];
	process.env["HERDR_ENV"] = "1";
	process.env["HERDR_SOCKET_PATH"] = socket;
	t.after(async () => {
		if (previous === undefined) delete process.env["HERDR_SOCKET_PATH"]; else process.env["HERDR_SOCKET_PATH"] = previous;
		await new Promise<void>((resolve, reject) => server.close(error => error ? reject(error) : resolve()));
		await rm(dir, { recursive: true, force: true });
	});
	const r = rig();
	t.after(() => r.invoke("session_shutdown"));
	r.opened({ skipped: "child" });
	r.board({ hosts: [], rows: [{ group: "running", kind: "agent", id: "one", name: "worker", what: "pi", host: "local", state: "working", activity: "", age_ms: 0 }] });
	await r.invoke("session_start");
	assert.ok(r.calls.some(call => call.slice(1).join(" ") === "board --open --owner w1:p1 --json"));
	await r.until(r.showsBoard);
	assert.ok(r.widgets.some(call => typeof call[1] === "function" && call[2]?.placement === "aboveEditor"));
	await r.invoke("session_shutdown");
});

test("an unreachable Herdr socket keeps the existing above-editor widget", async t => {
	withPane(t);
	const previous = process.env["HERDR_SOCKET_PATH"];
	process.env["HERDR_ENV"] = "1";
	process.env["HERDR_SOCKET_PATH"] = "/nonexistent-dogsled-herdr.sock";
	t.after(() => { if (previous === undefined) delete process.env["HERDR_SOCKET_PATH"]; else process.env["HERDR_SOCKET_PATH"] = previous; });
	const r = rig();
	t.after(() => r.invoke("session_shutdown"));
	r.board({ hosts: [], rows: [{ group: "running", kind: "agent", id: "one", name: "worker", what: "pi", host: "local", state: "working", activity: "", age_ms: 0 }] });
	await r.invoke("session_start");
	await r.until(r.showsBoard);
	assert.ok(r.widgets.some(call => typeof call[1] === "function" && call[2]?.placement === "aboveEditor"));
	assert.ok(!r.calls.some(call => call.includes("--open")));
	await r.invoke("session_shutdown");
});

test("registers the dogsled tools, the panel command, and the message renderer", () => {
	const r = rig();
	assert.deepEqual(r.servers.map(s => (s as [string, Record<string, unknown>])[0]), ["dogsled"]);
	const config = (r.servers[0] as [string, Record<string, unknown>])[1];
	assert.deepEqual([config["args"], config["exposure"]], [["mcp"], "direct"]);
	// Longer than the server's ten-minute setup budget (`budget::SETUP_LIMIT`).
	assert.ok(Number(config["timeout"]) > 600);
	assert.match(String(config["description"]), /End every turn with the native end_turn tool/);
	// The native end_turn replaces the server's, so the model sees one. Rare tools load on demand.
	assert.deepEqual(config["toolExposure"], {
		end_turn: "hidden",
		"transfer_*": "deferred",
		"recovery_*": "deferred",
		claim: "deferred",
		accept: "deferred",
		lead: "deferred",
		retire_preparation: "deferred",
		repo_open: "deferred",
		drop: "deferred",
	});
	assert.ok(r.tools.has("end_turn"));
	assert.ok(!String(config["description"]).includes("dogsled done"));
	assert.ok(r.commands.has("dogsled"));
	// The card names the sender and kind and shows the text, folded past 12 lines.
	const long = Array.from({ length: 20 }, (_, i) => `line ${i}`).join("\n");
	const message = { content: "x", details: { records: [{ id: "m", kind: "reply", sender: "web (w2:p1 on netcup)", text: long, created_ms: 0 }] } };
	const lines = r.renderers.get("dogsled")(message, { expanded: false, outputPad: 1 }, plain).render(60).map((l: string) => l.trim());
	assert.ok(lines.includes("dogsled reply from web (w2:p1 on netcup)"), lines.join("\n"));
	assert.ok(lines.includes("line 11") && !lines.includes("line 12") && lines.includes("… 8 more lines"));
	const open = r.renderers.get("dogsled")(message, { expanded: true, outputPad: 1 }, plain).render(60).map((l: string) => l.trim());
	assert.ok(open.includes("line 19"));
});

test("end_turn records the kind and ends the run, and a refusal ends nothing", async () => {
	const r = rig();
	const tool = r.tools.get("end_turn") as { execute: (id: string, params: unknown) => Promise<{ terminate?: boolean }> };
	const result = await tool.execute("call", { kind: "done", message: "All merged." });
	assert.equal(result.terminate, true);
	assert.deepEqual(r.calls.at(-1)?.slice(1), ["end-turn", "--kind", "done", "--message", "All merged.", "--json"]);
	const calls = r.calls.length;
	await assert.rejects(tool.execute("call", { kind: "finished", message: "x" }), /kind must be one of/);
	await assert.rejects(tool.execute("call", { kind: "reply", message: " " }), /needs a message/);
	assert.equal(r.calls.length, calls);
});

test("sends hidden context only when it changes on the active branch", async () => {
	const r = rig();
	await r.tools.get("todo").execute("setup", { op: "view" }, undefined, undefined, r.ctx);
	assert.equal(r.calls.length, 0);
	const start = () => r.invoke("before_agent_start", { systemPrompt: "base" });
	const message = (status: string) => ({ customType: "dogsled", display: false, content: `## Your work and fleet status\n${status}` });
	const up = message("local service: up · agents 0");
	assert.deepEqual(await start(), { message: up });
	assert.deepEqual(r.calls.map(call => call.slice(1)), [["unit", "prepared"], ["unit", "settlements"], ["unit", "awaiting-release"], ["hook", "context", "--harness", "pi"]]);
	const session = r.ctx.sessionManager;
	const upEntry = session.appendCustomMessageEntry(up.customType, up.content, up.display);
	session.appendCustomMessageEntry("dogsled", "Inbox message", true);
	assert.equal(await start(), undefined);

	r.context("local service: down · agents ?\n");
	const down = message("local service: down · agents ?");
	assert.deepEqual(await start(), { message: down });
	session.appendCustomMessageEntry(down.customType, down.content, down.display);
	assert.equal(await start(), undefined);
	session.branch(upEntry);
	assert.deepEqual(await start(), { message: down });

	r.context("");
	assert.equal(await start(), undefined);
	r.context("local service: down · agents ?\n");
	r.fail();
	assert.equal(await start(), undefined);
	r.missing();
	assert.equal(await start(), undefined);
});

test("stop gate continues with a visible reminder and preserves prior boundary entries", async t => {
	withPane(t);
	const r = rig();
	const event = { outcome: "completed", context: { canContinue: true }, continue: false, entries: [{ type: "custom", customType: "other", data: 1 }] };
	r.gate("Before you stop: child (uncommitted).\n");
	const result = await r.invoke("agent_before_settle", event);
	assert.deepEqual(result, { entries: [...event.entries, { type: "custom_message", customType: "dogsled", content: "Before you stop: child (uncommitted).", display: true }], continue: true });
	assert.deepEqual(r.calls[0]?.slice(1), ["hook", "gate"]);
	r.gate("");
	assert.equal(await r.invoke("agent_before_settle", event), undefined);
	const count = r.calls.length;
	for (const patch of [{ outcome: "aborted" }, { outcome: "error" }, { continue: true }]) {
		assert.equal(await r.invoke("agent_before_settle", { ...event, ...patch }), undefined);
	}
	assert.equal(r.calls.length, count);
	// A normal stop ends on the assistant, so Pi reports the pre-reminder context as not continuable.
	const assistantFinal = { ...event, context: { canContinue: false } };
	r.gate("");
	const before = r.calls.length;
	assert.equal(await r.invoke("agent_before_settle", assistantFinal), undefined);
	assert.deepEqual(r.calls.slice(before).map(c => c.slice(1)), [["hook", "gate"]]);
	r.gate("Before you stop: child (uncommitted).\n");
	assert.deepEqual(await r.invoke("agent_before_settle", assistantFinal), { entries: [...event.entries, { type: "custom_message", customType: "dogsled", content: "Before you stop: child (uncommitted).", display: true }], continue: true });
	r.fail();
	await assert.rejects(r.invoke("agent_before_settle", event), /stop gate failed/);
	r.missing();
	await assert.rejects(r.invoke("agent_before_settle", event), /ENOENT/);
});

test("stop gate shows cleanup warnings, dirty worktrees, and failures without interpreting them", async t => {
	withPane(t);
	const r = rig();
	for (const content of [
		"Cleanup repository warnings:\n/missing: repository entry /missing in repositories.json. Hand the fix to a dogsled agent.",
		"Landed worktrees still have dirty files:\n/repo/.worktrees/x (branch feat/x): its commits are already in the default branch. Dirty paths: notes.txt.",
		"Cleanup pass at 123 ms failed:\nworkspace list: survey unavailable",
	]) {
		r.gate(`${content}\n`);
		const result = await r.invoke("agent_before_settle", { outcome: "completed", context: { canContinue: true }, entries: [] });
		assert.deepEqual(result, { entries: [{ type: "custom_message", customType: "dogsled", content, display: true }], continue: true });
		r.gate("");
		assert.equal(await r.invoke("agent_before_settle", { outcome: "completed", context: { canContinue: true } }), undefined);
	}
});

test("the stop gate does not query fleet-wide work without an owner", async t => {
	const previous = process.env["HERDR_PANE_ID"];
	delete process.env["HERDR_PANE_ID"];
	t.after(() => { if (previous !== undefined) process.env["HERDR_PANE_ID"] = previous; });
	const r = rig();
	assert.equal(await r.invoke("agent_before_settle", { outcome: "completed", context: { canContinue: true } }), undefined);
	assert.equal(r.calls.length, 0);
});

test("the board widget follows one publication subscription and stops at shutdown", async (t) => {
	withPane(t);
	t.mock.timers.enable({ apis: ["setInterval"] });
	const r = rig();
	t.after(() => r.invoke("session_shutdown"));
	await r.invoke("session_start");
	// Claims first, so this pane is a registered reader before anyone sends to it.
	assert.deepEqual(r.calls[0]?.slice(1, 3), ["inbox", "claim"]);
	assert.deepEqual(r.widgets.at(-1), ["dogsled", undefined]);
	r.board({ hosts: [{ label: "local", service: "up", reachable: true, busy: 1, cores: 8, eligible: true }],
		rows: [{ group: "running", kind: "job", id: "j1", name: "cargo test", what: "job", host: "local", state: "running", activity: "cargo test", age_ms: 60_000 }] });
	await r.until(r.showsBoard);
	const [key, , options] = r.widgets.at(-1);
	assert.deepEqual([key, options], ["dogsled", { placement: "aboveEditor" }]);
	const lines: string[] = r.widget().render(80);
	assert.deepEqual(lines.map(line => line.trim().split(/ {2,}/)), [["dogsled", "1 working", "local ▰▱▱▱ 1/8"], ["WORKING"], ["▸ cargo test", "job", "local", "cargo test", "1m"]]);
	// The refresh timer neither reads the board nor subscribes again while subscribed.
	const drawn = r.next();
	t.mock.timers.tick(10_000);
	r.board({ hosts: [], rows: [{ group: "running", kind: "job", id: "j2", name: "lints", what: "job", host: "local", state: "running", activity: "lints", age_ms: 0 }] });
	await drawn;
	await r.until(() => r.widget().render(80).join("\n").includes("lints"));
	assert.deepEqual(r.subscriptions(), ["board --watch --json --owner w1:p1"]);
	assert.equal(r.calls.some(call => call[1] === "board" && !call.includes("--open")), false);
	await r.invoke("session_shutdown");
	const after = r.calls.length;
	t.mock.timers.tick(10_000);
	assert.equal(r.calls.length, after);
	assert.deepEqual(r.widgets.at(-1), ["dogsled", undefined]);
	assert.equal(r.subscriptions().length, 1);
});

test("an unavailable publication is reported once and the next frame recovers", async (t) => {
	withPane(t);
	t.mock.timers.enable({ apis: ["setInterval"] });
	const r = rig();
	t.after(() => r.invoke("session_shutdown"));
	r.unavailable("observation unavailable: board was not published");
	r.unavailable("observation unavailable: board was not published");
	r.board({ hosts: [], rows: [{ group: "waiting", kind: "agent", id: "t1", name: "lints", what: "pi · sol", host: "any", state: "queued", activity: "for a host with room", age_ms: 0 }] });
	await r.invoke("session_start");
	await r.until(r.showsBoard);
	const failures = () => r.notices.filter(n => String((n as unknown[])[0]) === "observation unavailable: board was not published").length;
	assert.equal(failures(), 1);
	await r.invoke("session_shutdown");
});

test("a stopped publisher keeps the last board, and the refresh timer subscribes again", async (t) => {
	withPane(t);
	t.mock.timers.enable({ apis: ["setInterval"] });
	const r = rig();
	t.after(() => r.invoke("session_shutdown"));
	r.publisherStops(true);
	r.board({ hosts: [], rows: [{ group: "running", kind: "job", id: "j1", name: "tests", what: "job", host: "local", state: "running", activity: "tests", age_ms: 0 }] });
	await r.invoke("session_start");
	const stopped = (n: unknown) => String((n as unknown[])[0]) === "Dogsled observation unavailable: observation unavailable: publisher stopped";
	await r.until(() => r.notices.some(stopped));
	assert.ok(r.showsBoard());
	assert.match(r.widget().render(100).join("\n"), /tests/);
	r.publisherStops(false);
	r.board({ hosts: [], rows: [{ group: "running", kind: "job", id: "j2", name: "lints", what: "job", host: "local", state: "running", activity: "lints", age_ms: 0 }] });
	t.mock.timers.tick(10_000);
	await r.until(() => r.widget().render(100).join("\n").includes("lints"));
	assert.equal(r.subscriptions().length, 2);
	assert.equal(r.notices.filter(stopped).length, 1);
	await r.invoke("session_shutdown");
});

test("repeated subscription failures do not alternate generic and specific notices", { timeout: 5_000 }, async (t) => {
	withPane(t);
	t.mock.timers.enable({ apis: ["setInterval"] });
	const r = rig();
	t.after(() => r.invoke("session_shutdown"));
	const error = "observation unavailable: dogsled serve is not running";
	r.publisherFails(error);
	await r.invoke("session_start");
	await r.until(() => r.notices.length > 0);
	assert.deepEqual(r.notices, [[error, "error"]]);

	t.mock.timers.tick(10_000);
	await r.until(() => r.subscriptions().length === 2);
	assert.deepEqual(r.notices, [[error, "error"]]);
});

test("a terminal CLI error is shown once, retains the board, and permits recovery", { timeout: 5_000 }, async (t) => {
	withPane(t);
	t.mock.timers.enable({ apis: ["setInterval"] });
	const r = rig();
	t.after(() => r.invoke("session_shutdown"));
	const error = "observation disconnected: publisher stopped";
	r.publisherFails(error);
	r.board({ hosts: [], rows: [{ group: "running", kind: "job", id: "j1", name: "tests", what: "job", host: "local", state: "running", activity: "tests", age_ms: 0 }] });
	await r.invoke("session_start");
	await r.until(() => r.notices.length > 0);
	assert.deepEqual(r.notices, [[error, "error"]]);
	assert.match(r.widget().render(100).join("\n"), /tests/);
	assert.match(r.widget().render(100).join("\n"), /publisher stopped/);

	r.publisherFails(undefined);
	r.board({ hosts: [], rows: [{ group: "running", kind: "job", id: "j2", name: "lints", what: "job", host: "local", state: "running", activity: "lints", age_ms: 0 }] });
	t.mock.timers.tick(10_000);
	await r.until(() => r.widget().render(100).join("\n").includes("lints"));
	assert.equal(r.subscriptions().length, 2);
	assert.doesNotMatch(r.widget().render(100).join("\n"), /publisher stopped/);
	assert.deepEqual(r.notices, [[error, "error"]]);
});

test("the board widget steps aside while /dogsled is open, so no row shows twice", async (t) => {
	withPane(t);
	t.mock.timers.enable({ apis: ["setInterval"] });
	const r = rig();
	t.after(() => r.invoke("session_shutdown"));
	r.board({ hosts: [], rows: [{ group: "running", kind: "job", id: "j1", name: "make", what: "job", host: "local", state: "running", activity: "make", age_ms: 0 }] });
	await r.invoke("session_start");
	await r.until(r.showsBoard);
	let during: unknown;
	const ctx = { ...r.ctx, ui: { ...r.ctx.ui, custom: async () => { during = r.widgets.at(-1)[1]; return undefined; } } };
	await r.commands.get("dogsled").handler("", ctx);
	assert.equal(during, undefined);
	assert.equal(typeof r.widgets.at(-1)[1], "function");
	await r.invoke("session_shutdown");
});

test("Alt+W and /work expand the same above-editor widget without an overlay or editor changes", async (t) => {
	withPane(t);
	t.mock.timers.enable({ apis: ["setInterval"] });
	const r = rig();
	t.after(() => r.invoke("session_shutdown"));
	r.board({ hosts: [], rows: [{ group: "running", kind: "job", id: "j1", name: "tests", what: "job", host: "local", state: "running", activity: "tests", age_ms: 0 }] });
	await r.invoke("session_start");
	await r.until(r.showsBoard);
	const compact = r.widget().render(100);
	// History is published with the board: no command joins items, jobs, and machines.
	const historyReads = () => r.calls.filter(args => ["ps", "items", "machine"].includes(args[1] ?? "")).length;
	assert.equal(historyReads(), 0);
	const ctx = { ...r.ctx, ui: { ...r.ctx.ui,
		custom: async () => assert.fail("work must never open a custom screen"),
		setEditorText: () => assert.fail("draft must remain untouched"),
	} };
	await r.shortcuts.get("alt+w").handler(ctx);
	assert.deepEqual(r.widgets.at(-1)[2], { placement: "aboveEditor" });
	const panel = r.widget();
	assert.ok(panel.render(100).length > compact.length);
	assert.match(panel.render(100).join("\n"), /tests/);
	await r.commands.get("work").handler("", ctx);
	assert.deepEqual(r.widget().render(100), compact);
	const drawn = r.next();
	t.mock.timers.tick(10_000);
	// Unchanged observations do not redraw on a timer; deliver the next publication.
	r.board({ hosts: [], rows: [{ group: "running", kind: "job", id: "j1", name: "tests", what: "job", host: "local", state: "running", activity: "tests", age_ms: 0 }] });
	await drawn;
	assert.equal(historyReads(), 0);
	await r.invoke("session_shutdown");
});

test("work navigation uses modified keys and resets on session replacement", async t => {
	withPane(t);
	t.mock.timers.enable({ apis: ["setInterval"] });
	const r = rig();
	t.after(() => r.invoke("session_shutdown"));
	await r.invoke("session_start");
	await r.shortcuts.get("alt+w").handler(r.ctx);
	const panel = r.widget();
	await r.shortcuts.get("alt+]").handler(r.ctx);
	assert.match(panel.render(100).join("\n"), /\[TODOS\]/);
	// The work panel's own keys are all alt-modified; the plan mode keeps its own shortcut.
	const work = [...r.shortcuts.keys()].filter(key => key !== "ctrl+alt+p");
	assert.ok(work.length > 0 && work.every(key => key.startsWith("alt+")), work.join(" "));
	await r.invoke("session_start");
	assert.equal(r.widgets.at(-1)[1], undefined);
	await r.invoke("session_shutdown");
});

test("shutdown aborts a pending work confirmation before it can mutate a job", async t => {
	withPane(t);
	t.mock.timers.enable({ apis: ["setInterval"] });
	const r = rig();
	t.after(() => r.invoke("session_shutdown"));
	await r.invoke("session_start");
	let signal: AbortSignal | undefined;
	r.board({ hosts: [], rows: [{ group: "running", kind: "job", id: "j", name: "tests", what: "job", host: "local", state: "running", activity: "tests", age_ms: 0 }] });
	await r.until(r.showsBoard);
	let confirmed!: () => void;
	const finished = new Promise<void>(resolve => { confirmed = resolve; });
	Object.assign(r.ctx.ui, {
		confirm: async (_title: string, _body: string, options: { signal: AbortSignal }) => {
			signal = options.signal;
			await r.invoke("session_shutdown");
			confirmed();
			return true;
		},
	});
	await r.commands.get("work").handler("", r.ctx);
	r.widget().render(100);
	await r.shortcuts.get("alt+s").handler(r.ctx);
	await finished;
	assert.equal(signal?.aborted, true);
	assert.equal(r.calls.some(args => args[1] === "stop"), false);
});

test("without a Herdr pane the extension starts no commands and explains unavailable jobs", async t => {
	const previous = process.env["HERDR_PANE_ID"];
	delete process.env["HERDR_PANE_ID"];
	try {
		const r = rig();
		t.after(() => r.invoke("session_shutdown"));
		await r.invoke("session_start");
		assert.deepEqual(r.calls, []);
		const lines: string[] = r.widget().render(100);
		assert.match(lines.join(""), /Herdr owner pane/);
		await r.invoke("session_shutdown");
	} finally {
		if (previous !== undefined) process.env["HERDR_PANE_ID"] = previous;
	}
});

test("the extension's version is the package's, and a different dogsled binary is named once at start", async (t) => {
	withPane(t);
	t.mock.timers.enable({ apis: ["setInterval"] });
	const pkg = JSON.parse(await import("node:fs").then(f => f.readFileSync(new URL("../package.json", import.meta.url), "utf8")));
	assert.equal(VERSION, pkg.version);
	assert.equal(versionMismatch(`dogsled ${VERSION}\n`), undefined);
	assert.match(versionMismatch("dogsled 0.9.1\n") ?? "", new RegExp(`^dogsled 0\\.9\\.1 is on PATH, but this extension is ${VERSION.replaceAll(".", "\\.")}\\.`));
	const r = rig();
	t.after(() => r.invoke("session_shutdown"));
	await r.invoke("session_start");
	assert.equal(r.notices.length, 0);
	await r.invoke("session_shutdown");
	const old = rig();
	t.after(() => old.invoke("session_shutdown"));
	old.version("dogsled 0.9.1\n");
	await old.invoke("session_start");
	assert.deepEqual(old.notices.map(n => (n as unknown[])[1]), ["warning"]);
	await old.invoke("session_shutdown");
});

test("the extension registers the interview and submit_plan tools, the plan command, and its shortcut", () => {
	const r = rig();
	assert.ok(r.tools.has("interview"));
	assert.ok(r.tools.has("submit_plan"));
	assert.ok(r.commands.has("plan"));
	assert.ok(r.shortcuts.has("ctrl+alt+p"));
	assert.equal((r.tools.get("submit_plan") as { executionMode: string }).executionMode, "sequential");
});

test("the plan command restricts writes only while plan mode is on", async () => {
	const r = rig();
	await r.tools.get("todo").execute("setup", { op: "init", start: "fixture", items: [{ key: "fixture", content: "Test plan-mode writes", contract: {
		deliverable: "Exercise plan-mode gating with an active unit", scope: { repositoryId: "github.com/oisin-ee/dogsled", owns: ["plans/", "src/"], reads: [], generates: [] },
		acceptance: { kind: "review", artifact: "fixture", criterion: "write gating asserted" }, dependsOn: [], assignment: { kind: "self" },
	} }] }, undefined, undefined, r.ctx);
	const write = { type: "tool_call", toolName: "write", toolCallId: "c1", input: { path: "src/x.rs" } };
	assert.deepEqual(await r.invoke("tool_call", write), { block: false });
	await r.commands.get("plan").handler("", r.ctx);
	const blocked = await r.invoke("tool_call", write);
	assert.equal(blocked?.block, true);
	assert.match(String(blocked?.reason), /markdown file/);
	const allowed = await r.invoke("tool_call", { type: "tool_call", toolName: "write", toolCallId: "c2", input: { path: "plans/x.md" } });
	assert.deepEqual(allowed, { block: false });
	await r.commands.get("plan").handler("", r.ctx);
	assert.deepEqual(await r.invoke("tool_call", write), { block: false });
});

test("plan mode frames the task as a conversation message, not a system prompt change", async () => {
	const r = rig();
	await r.commands.get("plan").handler("", r.ctx);
	assert.equal(r.sent.length, 1);
	const [message] = r.sent[0] as [{ customType: string; content: string; display: boolean }];
	assert.equal(message.customType, "dogsled:plan-mode");
	assert.match(message.content, /end_turn kind ask and document/);
	assert.match(message.content, /```question/);
	assert.equal(message.display, true);
});
