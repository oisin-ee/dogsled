// Plan mode: the model explores read-only, writes one markdown plan, and asks its
// owner with end_turn ask. The outcome comes back later, through the dogsled inbox.
// While planning, the gate stops the model from changing anything but a
// markdown file. It is a guard against mistakes, not a sandbox: it can be
// wrong, and it does not cover every tool that can change a file.
import { readFile } from "node:fs/promises";
import { extname, isAbsolute, relative, resolve, sep } from "node:path";
import type { ExtensionAPI, ExtensionContext, ToolCallEvent, ToolCallEventResult } from "@earendil-works/pi-coding-agent";
import { Key } from "@earendil-works/pi-tui";
import type { Delivered } from "./inbox.ts";
import { type PortalClient, portalUrl, sleep } from "./portal-client.ts";
import { ServeClient } from "./serve-client.ts";

/** The custom message the framing note joins the conversation as. */
const PLAN_MODE_MESSAGE = "dogsled:plan-mode";

/** The file types the gate lets the model write while planning. */
const PLAN_EXTENSIONS = new Set([".md", ".mdx"]);

/** The message the model reads when planning starts. */
const PLANNING_MESSAGE =
	"Plan mode is on. Explore the repository read-only: read files, search, and run read-only commands. " +
	"Write the plan as one markdown file in the working directory. " +
	"Where you need your owner's answer, put it in the plan as a fenced ```question block that holds one question as JSON: " +
	"{ \"id\", \"type\": \"single\" | \"multi\" | \"text\", \"question\", \"options\"?, \"recommended\"? }. " +
	"Then end your turn with end_turn kind ask and document set to that file. " +
	"Your owner approves, requests changes, or rejects, and the outcome comes to your inbox. " +
	"After requested changes, change the file and ask again with the same document. " +
	"Do not change any other file until the plan is approved.";

/** The bash commands the gate blocks while planning. */
const BLOCKED_COMMANDS = ["tee", "rm", "mv", "cp", "mkdir", "touch", "sed -i", "git commit", "git push", "git checkout", "git reset", "npm install"];

/** The portal's decision about one plan. */
export interface Decision {
	review_id: string;
	path: string;
	decision: "approved" | "changes_requested";
	message: string;
	plan_content: string;
}

/** The approved document and reviewer feedback passed to pi-todo. */
export interface PlanApproved {
	cwd: string;
	planFilePath: string;
	planContent: string;
	feedback?: string;
}

/** The parts of the extension API that plan mode uses. */
export interface PlanHost {
	sendUserMessage(content: string, options?: { deliverAs?: "steer" | "followUp" }): void;
	sendMessage(message: { customType: string; content: string; display: boolean }, options?: { triggerTurn?: boolean; deliverAs?: "steer" | "followUp" }): void;
}

/** Whether a path stays inside the working directory and ends in a plan file type. */
export function planPathAllowed(path: string, cwd: string): boolean {
	if (!path) return false;
	const target = isAbsolute(path) ? resolve(path) : resolve(cwd, path);
	const inside = relative(cwd, target);
	if (inside.startsWith("..") || inside.split(sep).includes("..")) return false;
	return PLAN_EXTENSIONS.has(extname(target).toLowerCase());
}

/** The quoted parts of a command, which are text and not shell syntax. */
function withoutQuoted(command: string): string {
	return command.replace(/'[^']*'/g, "''").replace(/"[^"]*"/g, '""');
}

/** Why a bash command is blocked while planning, or undefined when it is allowed. */
export function bashBlocked(command: string): string | undefined {
	const text = withoutQuoted(command);
	// Every write redirect, unless it only throws the output away or duplicates a descriptor.
	for (const match of text.matchAll(/>>?/g)) {
		const rest = text.slice(match.index + match[0].length).trimStart();
		if (rest.startsWith("/dev/null") || rest.startsWith("&")) continue;
		return "a write redirect";
	}
	for (const blocked of BLOCKED_COMMANDS) {
		const pattern = new RegExp(`(?:^|[;&|(\\s])${blocked.replace(/[ -]/g, "\\$&")}(?![\\w-])`, "m");
		if (pattern.test(text)) return blocked;
	}
	return undefined;
}

/** The path a write or edit tool call targets. */
function targetPath(input: unknown): string {
	if (typeof input !== "object" || input === null) return "";
	const path = (input as { path?: unknown }).path;
	return typeof path === "string" ? path : "";
}

/** The command a bash tool call runs. */
function bashCommand(input: unknown): string {
	if (typeof input !== "object" || input === null) return "";
	const command = (input as { command?: unknown }).command;
	return typeof command === "string" ? command : "";
}

/** The reason a tool call is blocked while planning, or undefined when it is allowed. */
function planningBlock(event: ToolCallEvent, cwd: string): string | undefined {
	if (event.toolName === "write" || event.toolName === "edit") {
		const path = targetPath(event.input);
		if (!planPathAllowed(path, cwd)) return `Planning is on: ${event.toolName} may only change a markdown file (.md or .mdx) inside ${cwd}. The target was ${path || "(no path)"}.`;
		return undefined;
	}
	if (event.toolName === "bash") {
		const blocked = bashBlocked(bashCommand(event.input));
		if (blocked) return `Planning is on: this command uses ${blocked}, which changes files. Explore read-only until the plan is approved.`;
	}
	return undefined;
}

interface ReviewCreated { id: string; revision: number }

/** The part of a served ask that the approval handoff reads. */
interface ServedAsk { revisions?: { n?: unknown; content?: unknown }[] }

/** The plan-mode state of one Pi session. */
export class PlanMode {
	private readonly pi: PlanHost;
	private readonly client: PortalClient;
	private readonly approved: (plan: PlanApproved, ctx: ExtensionContext) => void;
	private planning = false;
	private framed = false;
	private watching: AbortController | undefined;
	/** The approved ask revisions this session already handed on. */
	private readonly handed = new Set<string>();
	/** The reviews this session already delivered, so a reconnect never delivers one twice. */
	private readonly delivered = new Set<string>();
	/** The reviews the portal acknowledged. A review that was delivered but not acked is acked again, not delivered again. */
	private readonly acked = new Set<string>();

	constructor(pi: PlanHost, approved: (plan: PlanApproved, ctx: ExtensionContext) => void, client: PortalClient = new ServeClient()) {
		this.pi = pi;
		this.approved = approved;
		this.client = client;
	}

	/** Whether the model is planning. */
	get active(): boolean { return this.planning; }

	/** Enter or leave planning. Entering frames the task once. */
	toggle(): void {
		if (this.planning) this.stop();
		else this.start();
	}

	/** Enter planning and frame the task. */
	start(): void {
		this.planning = true;
		if (this.framed) return;
		this.framed = true;
		// A conversation message, not a system prompt change: the plan mode frames the task
		// for this turn only, and the system prompt stays as the session wrote it.
		this.pi.sendMessage({ customType: PLAN_MODE_MESSAGE, content: PLANNING_MESSAGE, display: true }, { triggerTurn: true });
	}

	/** Leave planning and lift its write restrictions. */
	stop(): void {
		this.planning = false;
	}

	/** The tool call gate. It blocks changes while planning and lets everything else through. */
	gate(event: ToolCallEvent, ctx: ExtensionContext): ToolCallEventResult | undefined {
		if (!this.planning) return undefined;
		const reason = planningBlock(event, ctx.cwd);
		if (!reason) return undefined;
		return { block: true, reason };
	}

	/** Hand an approved plan ask on to the todo handoff, once, and leave planning. The inbox
	 * message already put the outcome text in the transcript, so only an approval acts. */
	async outcome(record: Delivered, ctx: ExtensionContext): Promise<void> {
		const ask = record.ask;
		if (record.kind !== "answer" || ask?.outcome !== "approve" || !ask.path) return;
		const key = `${ask.ask}@${ask.revision}`;
		if (this.handed.has(key)) return;
		const served = await this.client.json<ServedAsk>("GET", `/api/hosts/local/asks/${encodeURIComponent(ask.ask)}`);
		const content = served?.revisions?.find(revision => revision.n === ask.revision)?.content;
		if (typeof content !== "string") throw new Error(`dogsled serve has no revision ${ask.revision} of ask ${ask.ask}`);
		this.approved({
			cwd: ctx.cwd,
			planFilePath: isAbsolute(ask.path) ? ask.path : resolve(ctx.cwd, ask.path),
			planContent: content,
			...(record.text ? { feedback: record.text } : {}),
		}, ctx);
		this.handed.add(key);
		this.stop();
	}

	/** Send a plan to the portal and start waiting for its decision. */
	async submit(filePath: string, ctx: ExtensionContext): Promise<ReviewCreated & { url: string }> {
		const path = isAbsolute(filePath) ? filePath : resolve(ctx.cwd, filePath);
		const content = await readFile(path, "utf8");
		const created = await this.client.json<ReviewCreated>("POST", "/api/reviews", {
			path, content, pane: process.env["HERDR_PANE_ID"] ?? "",
			session: ctx.sessionManager.getSessionId(), cwd: ctx.cwd,
		});
		const id = typeof created?.id === "string" ? created.id : "";
		const revision = Number(created?.revision);
		if (!id || !Number.isFinite(revision)) throw new Error("dogsled web did not return a review id and revision");
		const url = portalUrl(`/?review=${encodeURIComponent(id)}`, this.client.env);
		this.watch(ctx);
		return { id, revision, url };
	}

	/** Hold one decisions stream open until the session ends. */
	private watch(ctx: ExtensionContext): void {
		if (this.watching) return;
		const controller = new AbortController();
		this.watching = controller;
		const session = ctx.sessionManager.getSessionId();
		void this.stream(session, controller.signal, ctx);
	}

	/** Close the decisions stream. */
	stopWatching(): void {
		this.watching?.abort();
		this.watching = undefined;
	}

	private async stream(session: string, signal: AbortSignal, ctx: ExtensionContext): Promise<void> {
		let backoff = 500;
		while (!signal.aborted) {
			try {
				const events = await this.client.events(`/api/sessions/${encodeURIComponent(session)}/decisions`, signal);
				for await (const event of events) {
					if (signal.aborted) break;
					if (event.event !== "decision") continue;
					await this.decision(event.data, ctx);
				}
				backoff = 500;
			} catch {
				// The portal may be restarting. Reconnect with a longer wait.
			}
			if (signal.aborted) break;
			await sleep(backoff, signal);
			backoff = Math.min(backoff * 2, 30_000);
		}
	}

	/** Deliver one decision, acknowledge it, and hand the approved plan on. */
	async decision(payload: string, ctx: ExtensionContext): Promise<void> {
		let decision: Partial<Decision> | null;
		try { decision = JSON.parse(payload) as Partial<Decision> | null; }
		catch { return; }
		if (!decision || typeof decision.review_id !== "string" || !decision.review_id
			|| (decision.decision !== "approved" && decision.decision !== "changes_requested")
			|| typeof decision.path !== "string" || typeof decision.message !== "string" || typeof decision.plan_content !== "string") {
			return;
		}
		const review = decision.review_id;
		// A review the portal did not acknowledge is acked again, never delivered again.
		if (!this.delivered.has(review)) {
			this.delivered.add(review);
			const message = typeof decision.message === "string" ? decision.message : "";
			if (message) {
				// A running agent is steered, so the message joins the turn that is running.
				if (ctx.isIdle()) this.pi.sendUserMessage(message);
				else this.pi.sendUserMessage(message, { deliverAs: "steer" });
			}
			if (decision.decision === "approved") {
				const approved: PlanApproved = {
					cwd: ctx.cwd,
					planFilePath: typeof decision.path === "string" ? decision.path : "",
					planContent: typeof decision.plan_content === "string" ? decision.plan_content : "",
					...(message ? { feedback: message } : {}),
				};
				this.approved(approved, ctx);
				this.stop();
			}
		}
		if (this.acked.has(review)) return;
		await this.client.json<unknown>("POST", `/api/decisions/${encodeURIComponent(review)}/ack`).catch(() => undefined);
		this.acked.add(review);
	}
}

/** Register the plan mode: the submit tool, the command, and the shortcut. */
export function registerPlanMode(pi: ExtensionAPI, approved: (plan: PlanApproved, ctx: ExtensionContext) => void, client: PortalClient = new ServeClient()): PlanMode {
	const mode = new PlanMode(pi, approved, client);
	pi.registerTool({
		name: "submit_plan",
		label: "Submit plan",
		description: "Send the plan file to the Dogsled inbox without opening a browser tab. Write the plan as one markdown file in the working directory, then call this with its path. The decision arrives later as a message.",
		promptSnippet: "Send a written plan for review and wait for the decision.",
		parameters: {
			type: "object",
			required: ["filePath"],
			properties: { filePath: { type: "string", description: "Path of the markdown plan file, absolute or relative to the working directory" } },
		} as const,
		executionMode: "sequential",
		async execute(_toolCallId, params, _signal, _onUpdate, ctx) {
			const filePath = (params as { filePath?: unknown }).filePath;
			if (typeof filePath !== "string" || !filePath) throw new Error("submit_plan needs the path of the plan file");
			const review = await mode.submit(filePath, ctx);
			return {
				content: [{ type: "text", text: `Submitted revision ${review.revision}: ${review.url}. The decision arrives later as a message; end your turn.` }],
				details: review,
			};
		},
	});
	pi.registerCommand("plan", {
		description: "Toggle plan mode (Ctrl+Alt+P)",
		handler: async () => { mode.toggle(); },
	});
	pi.registerShortcut(Key.ctrlAlt("p"), {
		description: "Toggle plan mode",
		handler: async () => { mode.toggle(); },
	});
	return mode;
}
