// Plan mode: the model explores read-only, writes one markdown plan, and asks its
// owner with end_turn ask. The outcome comes back later, through the dogsled inbox.
// While planning, the gate stops the model from changing anything but a
// markdown file. It is a guard against mistakes, not a sandbox: it can be
// wrong, and it does not cover every tool that can change a file.
import { extname, isAbsolute, relative, resolve, sep } from "node:path";
import type { ExtensionAPI, ExtensionContext, ToolCallEvent, ToolCallEventResult } from "@earendil-works/pi-coding-agent";
import { Key } from "@earendil-works/pi-tui";
import type { Delivered } from "./inbox.ts";
import type { PortalClient } from "./portal-client.ts";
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
	"Put a screenshot in the plan as a Markdown image, ![caption](shot.png), with the path relative to the plan file; your owner sees it in place. " +
	"Then end your turn with end_turn kind ask and document set to that file. " +
	"Your owner approves, requests changes, or rejects, and the outcome comes to your inbox. " +
	"After requested changes, change the file and ask again with the same document. " +
	"Do not change any other file until the plan is approved.";

/** The bash commands the gate blocks while planning. */
const BLOCKED_COMMANDS = ["tee", "rm", "mv", "cp", "mkdir", "touch", "sed -i", "git commit", "git push", "git checkout", "git reset", "npm install"];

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

/** The part of a served ask that the approval handoff reads. */
interface ServedAsk { revisions?: { n?: unknown; content?: unknown }[] }

/** The plan-mode state of one Pi session. */
export class PlanMode {
	private readonly pi: PlanHost;
	private readonly client: PortalClient;
	private readonly approved: (plan: PlanApproved, ctx: ExtensionContext) => void;
	private planning = false;
	private framed = false;
	/** The approved ask revisions this session already handed on. */
	private readonly handed = new Set<string>();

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
}

/** Register the plan mode: the command and the shortcut. */
export function registerPlanMode(pi: ExtensionAPI, approved: (plan: PlanApproved, ctx: ExtensionContext) => void, client: PortalClient = new ServeClient()): PlanMode {
	const mode = new PlanMode(pi, approved, client);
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
