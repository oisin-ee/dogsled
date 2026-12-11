import { readFileSync } from "node:fs";
import type { ExtensionAPI, ExtensionContext } from "@earendil-works/pi-coding-agent";
import { Box, Text, Key } from "@earendil-works/pi-tui";
import { type Board, clean, herdrAvailable } from "./board.ts";
import { WorkTodo, TodoPublisher } from "./work-todo.ts";
import { UnitBridge } from "./unit-bridge.ts";
import { workBoard, workText, type WorkState } from "./work.ts";
import { type Details, deliveredRecords, InboxReader, MESSAGE_TYPE } from "./inbox.ts";
import { openPanel } from "./panel.ts";
import type { JobHistory } from "./work-history.ts";
import { Observation, type Observed } from "./observation.ts";
import { WorkPanel, WorkDetail, runWorkAction, type WorkAction, type WorkCursor, type WorkData, type WorkTab } from "./work-panel.ts";
import { registerPlanMode } from "./plan-mode.ts";
import { registerActivity } from "./activity.ts";
import { registerSettings } from "./settings.ts";
import { registerEndTurn } from "./end-turn.ts";
import { ServeClient } from "./serve-client.ts";
import { createTodo } from "./todo/src/index.ts";

const REFRESH_MS = 10_000;
// The server's setup budget (`budget::SETUP_LIMIT`, 600 s) plus a minute for the reply.
const MCP_TIMEOUT_S = 660;

/** The version this extension ships with; the dogsled binary on PATH must match it. */
export const VERSION: string = JSON.parse(readFileSync(new URL("../package.json", import.meta.url), "utf8")).version;

/** Why `output` of `dogsled --version` does not match this extension, or undefined when it does. */
export function versionMismatch(output: string): string | undefined {
	const found = /^dogsled (\S+)/.exec(output.trim())?.[1];
	if (found === VERSION) return undefined;
	return `dogsled ${found ?? "(unknown version)"} is on PATH, but this extension is ${VERSION}. Install dogsled ${VERSION} on every host so the two match.`;
}

export default function dogsled(pi: ExtensionAPI) {
	const todo = createTodo(pi, {
		seedPath: () => {
			const value = pi.getFlag("todo-unit-file");
			return typeof value === "string" ? value : undefined;
		},
		afterClose: ctx => units.release(ctx),
	});
	const binary = process.env["DOGSLED_BIN"] ?? "dogsled";
	const owner = process.env["HERDR_PANE_ID"];
	let timer: ReturnType<typeof setInterval> | undefined;
	let generation = 0;
	let refresh: Promise<void> | undefined;
	let board: Board = { hosts: [], rows: [] };
	let failure: string | undefined;

	// Keep everyday tools direct and let tool search discover infrequent operations.
	// The server reads HERDR_PANE_ID from this process's environment to know its caller.
	pi.registerMcpServer("dogsled", {
		command: binary,
		args: ["mcp"],
		exposure: "direct",
		toolExposure: {
			// The native `end_turn` below replaces the server's: it ends the run when it succeeds.
			end_turn: "hidden",
			"transfer_*": "deferred",
			"recovery_*": "deferred",
			claim: "deferred",
			accept: "deferred",
			lead: "deferred",
			retire_preparation: "deferred",
			repo_open: "deferred",
			drop: "deferred",
			restart: "deferred",
		},
		// Close, lead, and repo_open run for up to the server's ten-minute setup budget. The
		// default 60 s request timeout would report them failed while they still run.
		timeout: MCP_TIMEOUT_S,
		description: "Spawn Pi, Claude, and Codex children and jobs on Herdr hosts, and message any agent through its inbox. End every turn with the native end_turn tool, and put your final reply in its message.",
	});
	registerEndTurn(pi, args => pi.exec(binary, args));

	async function exec(args: string[]) {
		const result = await pi.exec(binary, args);
		if (result.code !== 0) throw new Error(`dogsled ${args[0]} failed: ${result.stderr.trim() || `exit ${result.code}`}`);
		return result.stdout;
	}

	const inbox = new InboxReader(pi, exec);
	const units = new UnitBridge(pi, binary, todo.tasks);
	// The host's serve owns live activity and model settings on every host.
	const serve = new ServeClient();
	registerActivity(pi, serve, owner);
	// A restart quits Pi when its turn ends. Inbox records that arrive meanwhile wait for the
	// restarted Pi, which reads the same terminal's inbox.
	registerSettings(pi, serve, owner, () => inbox.stop());
	// Plan mode reads an approved plan's revision from the host's serve.
	const planMode = registerPlanMode(pi, todo.approve, serve);
	// One handler owns the tool call: the unit bridge first, then the plan-mode gate.
	pi.on("tool_call", async (event, ctx) => {
		const result = await units.call(event, ctx);
		if (result) return result;
		return planMode.gate(event, ctx);
	});
	pi.on("tool_execution_end", (event, ctx) => units.ended(event.toolCallId, ctx));

	// Custody receipts are audit facts only. They never call todo or its provider.
	pi.on("tool_result", event => {
		const kind = event.toolName === "mcp__dogsled__claim" ? "claim"
			: event.toolName === "mcp__dogsled__accept" ? "accept" : undefined;
		if (!kind || event.isError) return;
		for (const block of event.content) {
			if (block.type !== "text") continue;
			let receipt: unknown;
			try { receipt = JSON.parse(block.text); } catch { continue; }
			if (!receipt || typeof receipt !== "object"
				|| !("kind" in receipt) || receipt.kind !== kind
				|| !("item" in receipt) || typeof receipt.item !== "string"
				|| !("revision" in receipt) || typeof receipt.revision !== "number") continue;
			if (kind === "claim") {
				if (!("outcome" in receipt) || !["claimed", "held"].includes(String(receipt.outcome))
					|| !("custodianPane" in receipt) || typeof receipt.custodianPane !== "string") continue;
			} else if (!("resultId" in receipt) || typeof receipt.resultId !== "string"
				|| !("reviewId" in receipt) || typeof receipt.reviewId !== "string") continue;
			pi.appendEntry("dogsled.custody.v1", receipt);
		}
	});

	pi.registerMessageRenderer<Details>(MESSAGE_TYPE, (message, { expanded, outputPad }, theme) => {
		const records = message.details?.records ?? [];
		const box = new Box(outputPad, 1, text => theme.bg("customMessageBg", text));
		const body = records.map(r => {
			const head = `${theme.fg("customMessageLabel", theme.bold(`dogsled ${clean(r.kind)}`))} ${theme.fg("muted", `from ${clean(r.sender)}`)}`;
			const lines = r.text.split("\n");
			const shown = expanded || lines.length <= 12 ? r.text : `${lines.slice(0, 12).join("\n")}\n${theme.fg("dim", `… ${lines.length - 12} more lines`)}`;
			return `${head}\n${shown}`;
		}).join("\n\n");
		box.addChild(new Text(body || String(message.content), 0, 0));
		return box;
	});

	let panelOpen = false;
	let workOpen = false;
	let history: JobHistory = { jobs: [] };
	let workPanel: WorkPanel | undefined;
	let workDetail: WorkDetail | undefined;
	let detail: { title: string; body: string } | undefined;
	let cursor: WorkCursor = { tab: "all", selected: undefined, history: false };
	let workAbort: AbortController | undefined;
	let context: ExtensionContext | undefined;
	let requestWorkRender: (() => void) | undefined;
	let sideDisplay = false;
	let publicationFailure: string | undefined;
	// The session's one publication client. Board and history arrive as serve publishes them.
	const observation = owner ? new Observation(binary, owner, observed => {
		if (context) observe(context, observed);
	}) : undefined;
	const publisher = new TodoPublisher(owner ?? "", error => context?.ui.notify(`Todo publication failed: ${String(error)}`, "error"));
	const todos = new WorkTodo(todo.work, () => {
		if (context) { publishTodos(context); draw(context); }
	}, () => {
		if (context) void openWork(context, "todos").catch(error => context?.ui.notify(String(error), "error"));
	});

	function publishTodos(ctx: ExtensionContext): void {
		if (!owner) return;
		try { publisher.publish(todos.current); }
		catch (error) { ctx.ui.notify(`Todo publication failed: ${String(error)}`, "error"); }
	}

	async function publication(ctx: ExtensionContext): Promise<void> {
		if (!owner) return;
		publisher.configure();
		publishTodos(ctx);
	}

	/** A frame replaces the board and history; unavailability is said once and keeps the last ones. */
	function observe(ctx: ExtensionContext, observed: Observed): void {
		if (observed.frame) {
			failure = undefined;
			board = observed.frame.board;
			history = observed.frame.history;
		} else {
			if (observed.error !== failure) ctx.ui.notify(observed.error, "error");
			failure = observed.error;
		}
		draw(ctx);
	}

	function state(): WorkState {
		return { board, todo: todos.current, error: failure ?? todos.error };
	}

	function workData(): WorkData { return { ...state(), history }; }

	function collapseWork(ctx: ExtensionContext): void {
		workAbort?.abort();
		workAbort = undefined;
		workOpen = false;
		workPanel?.dispose();
		workPanel = undefined;
		workDetail = undefined;
		detail = undefined;
		draw(ctx);
	}

	async function openWork(ctx: ExtensionContext, tab: WorkTab): Promise<void> {
		if (sideDisplay && owner) { await exec(["board", "--open", "--owner", owner, "--json"]); return; }
		if (ctx.mode !== "tui") { ctx.ui.notify(workText(state()), "info"); return; }
		if (panelOpen) return;
		workOpen = true;
		detail = undefined;
		workDetail = undefined;
		cursor = { tab, selected: undefined, history: false };
		workPanel?.dispose();
		workPanel = undefined;
		// History is already published with the board: expanding reads nothing.
		draw(ctx);
	}

	async function act(ctx: ExtensionContext, action: WorkAction | undefined): Promise<void> {
		if (!action) { collapseWork(ctx); return; }
		if (workAbort) return;
		const interaction = new AbortController();
		workAbort = interaction;
		const current = generation;
		try {
			const body = await runWorkAction(action, ctx, exec, interaction.signal);
			if (current !== generation || interaction.signal.aborted) return;
			if (body !== undefined) { detail = { title: action.entry.label, body }; workDetail = undefined; }
			draw(ctx);
			await update(ctx);
		} catch (error) {
			if (current === generation && !interaction.signal.aborted) {
				detail = { title: "Work action unavailable", body: String(error) };
				workDetail = undefined;
				draw(ctx);
			}
		} finally {
			if (workAbort === interaction) workAbort = undefined;
		}
	}

	function draw(ctx: ExtensionContext) {
		if (ctx.mode !== "tui" || sideDisplay) return;
		workPanel?.update(workData());
		const data = state();
		if (panelOpen || (!workOpen && !data.board.rows.length && (!data.todo || data.todo.display.empty) && !data.error)) {
			ctx.ui.setWidget("dogsled", undefined);
			return;
		}
		if (requestWorkRender) { requestWorkRender(); return; }
		ctx.ui.setWidget("dogsled", tui => {
			requestWorkRender = () => tui.requestRender();
			return {
				render(width: number): string[] {
					const theme = ctx.ui.theme;
					if (!workOpen) return workBoard(state(), width, theme);
					if (detail) {
						workDetail ??= new WorkDetail(detail.title, detail.body, theme, () => tui.terminal.rows, () => tui.requestRender());
						workDetail.setTheme(theme);
						return workDetail.render(width);
					}
					workDetail = undefined;
					workPanel ??= new WorkPanel(workData(), cursor, theme, action => { void act(ctx, action); }, () => tui.requestRender(), () => tui.terminal.rows, todos);
					workPanel.setTheme(theme);
					return workPanel.render(width);
				},
				invalidate() { workPanel?.invalidate(); workDetail?.invalidate(); },
				dispose() { workPanel?.dispose(); workPanel = undefined; requestWorkRender = undefined; },
			};
		}, { placement: "aboveEditor" });
	}

	function update(ctx: ExtensionContext): Promise<void> {
		if (!owner) return Promise.resolve();
		if (refresh) return refresh;
		const current = generation;
		refresh = (async () => {
			await inbox.drain(ctx);
			try { await units.ready(ctx); await units.drain(ctx); } catch (error) { ctx.ui.notify(`Dogsled settlement delivery pending: ${String(error)}`, "warning"); }
			if (ctx.mode !== "tui") return;
			try { await publication(ctx); publicationFailure = undefined; }
			catch (error) {
				const text = `Todo publication unavailable: ${String(error)}`;
				if (text !== publicationFailure) ctx.ui.notify(text, "warning");
				publicationFailure = text;
			}
			// Resubscribe after the publisher went away. A live subscription costs nothing here.
			// The side display draws nothing, but /dogsled reads the same subscription.
			if (current === generation) observation?.start();
		})().finally(() => { refresh = undefined; });
		return refresh;
	}

	/** Dogsled answers `skipped` for a pane it launched: a child keeps the widget path. */
	async function openSide(ctx: ExtensionContext): Promise<boolean> {
		if (!owner) return false;
		try {
			const opened: unknown = JSON.parse(await exec(["board", "--open", "--owner", owner, "--json"]));
			return typeof opened === "object" && opened !== null && typeof (opened as Record<string, unknown>)["pane_id"] === "string";
		} catch (error) {
			ctx.ui.notify(`Dogsled side board unavailable: ${String(error)}`, "error");
			return false;
		}
	}

	pi.on("session_start", async (event, ctx) => {
		const releases = units.start(event.reason, ctx);
		const wasSide = sideDisplay;
		sideDisplay = Boolean(owner) && ctx.mode === "tui" && await herdrAvailable() && await openSide(ctx);
		if (ctx.mode === "tui" && (!sideDisplay || (!wasSide && requestWorkRender))) ctx.ui.setWidget("dogsled", undefined);
		await publisher.clear();
		requestWorkRender = undefined;
		workPanel?.dispose();
		if (timer) clearInterval(timer);
		observation?.stop();
		generation++;
		workAbort?.abort();
		workAbort = undefined;
		workOpen = false;
		workPanel = undefined;
		workDetail = undefined;
		detail = undefined;
		history = { jobs: [] };
		context = ctx;
		board = { hosts: [], rows: [] };
		failure = owner ? undefined : "Dogsled needs a Herdr owner pane";
		todos.start(ctx);
		await releases;
		if (!owner) { draw(ctx); return; }
		timer = setInterval(() => { void update(ctx); }, REFRESH_MS);
		timer.unref();
		await inbox.start(ctx);
		try {
			const mismatch = versionMismatch(await exec(["--version"]));
			if (mismatch) ctx.ui.notify(mismatch, "warning");
		} catch (error) {
			ctx.ui.notify(String(error), "error");
		}
		await update(ctx);
	});
	pi.on("session_shutdown", async (_event, ctx) => {
		units.stop();
		planMode.stop();
		workPanel?.dispose();
		generation++;
		workAbort?.abort();
		workAbort = undefined;
		workOpen = false;
		workPanel = undefined;
		workDetail = undefined;
		detail = undefined;
		if (timer) clearInterval(timer);
		timer = undefined;
		observation?.stop();
		history = { jobs: [] };
		inbox.stop();
		todos.stop();
		await publisher.clear();
		context = undefined;
		if (ctx.mode === "tui" && !sideDisplay) ctx.ui.setWidget("dogsled", undefined);
	});
	// A delivered message is in the transcript once Pi ends it: only then is it acknowledged.
	// An approved plan ask goes on to the todo handoff before its record is acknowledged.
	pi.on("message_end", async (event, ctx) => {
		for (const record of deliveredRecords(event.message)) {
			try { await planMode.outcome(record, ctx); }
			catch (error) { ctx.ui.notify(`Dogsled could not hand the approved plan to todo: ${error instanceof Error ? error.message : String(error)}`, "warning"); }
		}
		await inbox.ended(event.message);
	});
	pi.on("agent_settled", async (_event, ctx) => {
		inbox.settled();
		try { await units.settled(ctx); } catch (error) { ctx.ui.notify(`Dogsled unit acknowledgement pending: ${String(error)}`, "warning"); }
	});
	pi.on("agent_before_settle", async event => {
		// `context.canContinue` describes the transcript before this handler's entries. A normal stop
		// ends on the assistant, so it is false; the appended reminder is user context and makes the
		// continuation valid. The gate must run on every completed stop: it also requests the sweep.
		if (!owner || event.outcome !== "completed" || event.continue) return;
		// The Rust gate owns selection and durable deduplication across all harnesses.
		const result = await pi.exec(binary, ["hook", "gate"], { timeout: 6_000 });
		if (result.code !== 0) throw new Error(`dogsled stop gate failed: ${result.stderr.trim() || `exit ${result.code}`}`);
		if (!result.stdout.trim()) return;
		return {
			entries: [...event.entries, { type: "custom_message" as const, customType: MESSAGE_TYPE, content: result.stdout.trim(), display: true }],
			continue: true,
		};
	});
	pi.on("before_agent_start", async (_event, ctx) => {
		if (!units.guard(ctx)) return;
		try { await units.ready(ctx); } catch (error) { ctx.ui.notify(`Dogsled preparation recovery pending: ${String(error)}`, "warning"); }
		// Context is optional, including when the binary is absent or fails.
		let status: string;
		try {
			const result = await pi.exec(binary, ["hook", "context", "--harness", "pi"], { timeout: 6_000 });
			if (result.code !== 0) return;
			status = result.stdout.trim();
		} catch {
			return;
		}
		if (!status) return;
		const content = `## Your work and fleet status\n${status}`;
		// Read the active branch, not a process-local cache: resume and /tree can select a different history.
		const previous = ctx.sessionManager.getBranch().findLast(entry =>
			entry.type === "custom_message" && entry.customType === MESSAGE_TYPE && !entry.display);
		if (previous?.type === "custom_message" && previous.content === content) return;
		return { message: { customType: MESSAGE_TYPE, content, display: false } };
	});
	async function toggleWork(ctx: ExtensionContext): Promise<void> {
		if (workOpen) collapseWork(ctx);
		else await openWork(ctx, "all");
	}
	pi.registerCommand("restart", {
		description: "Restart this Pi in its pane on the same session: same conversation, name, model, and flags. Text after it becomes the first message.",
		handler: async (args, ctx) => {
			const message = args.trim();
			try {
				const line = await exec(["restart", ...(message ? ["--message", message] : [])]);
				ctx.ui.notify(line.trim(), "info");
			} catch (error) {
				ctx.ui.notify(error instanceof Error ? error.message : String(error), "error");
			}
		},
	});
	pi.registerCommand("work", {
		description: "Expand or collapse work above the editor (Alt+W)",
		handler: async (_args, ctx) => { await toggleWork(ctx); },
	});
	pi.registerShortcut(Key.alt("w"), { description: "Expand or collapse work above the editor", handler: toggleWork });
	for (const [key, input, description] of [
		["j", "\u001b[B", "Next work item / scroll down"], ["k", "\u001b[A", "Previous work item / scroll up"],
		["]", "\t", "Next work view"], ["i", "\r", "Inspect work / return to list"],
		["s", "s", "Stop selected job"], ["c", "c", "Cancel selected queued work"],
		["m", "m", "Message selected agent"], ["r", "r", "Refresh work"],
	] as const) {
		pi.registerShortcut(Key.alt(key), { description, handler: async (_ctx) => {
			if (!workOpen || panelOpen || workAbort || !context) return;
			if (detail) {
				if (key === "i") { detail = undefined; draw(context); }
				else if (key === "j" || key === "k") workDetail?.handleInput(input);
			} else workPanel?.handleInput(input);
		} });
	}
	pi.registerCommand("dogsled", {
		description: "Hosts, your children and jobs, profiles, and messages",
		handler: async (_args, ctx) => {
			if (ctx.mode !== "tui") {
				ctx.ui.notify(await exec(["board"]), "info");
				return;
			}
			if (panelOpen || workAbort) return;
			panelOpen = true;
			draw(ctx);
			try {
				await openPanel(ctx, exec, () => ({ board, error: failure }));
			} finally {
				panelOpen = false;
				draw(ctx);
			}
			await update(ctx);
		},
	});
}
