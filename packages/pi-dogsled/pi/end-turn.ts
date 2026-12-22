/**
 * `end_turn`: the agent's final reply for the turn, as a native tool that ends the run.
 *
 * Dogsled records the kind; the transcript keeps the message, which the portal and the
 * inbox show as the turn's reply even when later check-ins or reminders follow it.
 */
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";
import { getMarkdownTheme } from "@earendil-works/pi-coding-agent";
import { Container, Markdown, Text } from "@earendil-works/pi-tui";

export const END_TURN = "end_turn";
export const END_TURN_KINDS = ["reply", "done", "ask", "blocked", "waiting"] as const;
export type EndTurnKind = typeof END_TURN_KINDS[number];

const LABELS: Record<EndTurnKind, string> = { reply: "Reply", done: "Done", ask: "Asking", blocked: "Blocked", waiting: "Waiting" };

export const END_TURN_DESCRIPTION = "End every turn with this tool, as your last action. Put your whole final reply in `message`: it is what your owner reads, even when a check-in or reminder arrives later. `kind` says how the turn ends: done (whole task complete), ask (you need an answer from your owner), blocked (you cannot continue), waiting (for your own open children), or reply (anything else). With ask, give document (a plan file) or questions (a form). The outcome comes to your inbox. If you have an imported unit, complete it with todo and your acceptance evidence before done. Commit before done: dogsled closes you after that turn and keeps your branch. A refusal records nothing: fix the cause and call again. Write nothing after a successful call.";

type Run = (args: string[]) => Promise<{ code: number; stdout: string; stderr: string }>;

/** The checked arguments of a call, or the reason they are refused. Dogsled checks the
 * document and the form, and refuses both together. */
export function endTurnArgs(params: unknown): { kind: EndTurnKind; message: string; document?: string; questions?: string } {
	const { kind, message, document, questions } = (params ?? {}) as { kind?: unknown; message?: unknown; document?: unknown; questions?: unknown };
	if (typeof kind !== "string" || !(END_TURN_KINDS as readonly string[]).includes(kind)) throw new Error(`end_turn kind must be one of: ${END_TURN_KINDS.join(", ")}`);
	if (typeof message !== "string" || !message.trim()) throw new Error("end_turn needs a message: the reply your owner reads");
	if (document !== undefined && document !== null && typeof document !== "string") throw new Error("end_turn document must be the path of a Markdown file");
	return {
		kind: kind as EndTurnKind,
		message,
		...(typeof document === "string" ? { document } : {}),
		// A JSON string or a file path goes to dogsled as it came; an object goes as JSON.
		...(questions === undefined || questions === null ? {} : { questions: typeof questions === "string" ? questions : JSON.stringify(questions) }),
	};
}

/** The reason dogsled gave for a refusal. With `--json`, the CLI writes it to stdout. */
export function refusal(result: { code: number; stdout: string; stderr: string }): string {
	for (const line of result.stdout.split("\n").reverse()) {
		try {
			const body = JSON.parse(line) as { error?: unknown };
			if (typeof body.error === "string" && body.error) return body.error;
		} catch {
			// Not the error line.
		}
	}
	return result.stderr.trim() || `dogsled end-turn failed: exit ${result.code}`;
}

/** What the agent reads back, dogsled's note on where an outcome comes from, and the ask
 * that the turn posted. */
function ended(stdout: string): { note: string; ask?: string } {
	try {
		const { note, ask } = JSON.parse(stdout) as { note?: unknown; ask?: unknown };
		return {
			note: typeof note === "string" && note ? note : "Turn ended. Write nothing more.",
			...(typeof ask === "string" && ask ? { ask } : {}),
		};
	} catch {
		// No JSON body: the default note is right.
		return { note: "Turn ended. Write nothing more." };
	}
}

export function registerEndTurn(pi: ExtensionAPI, run: Run): void {
	pi.registerTool({
		name: END_TURN,
		label: "End turn",
		description: END_TURN_DESCRIPTION,
		promptSnippet: "End every turn with your final reply as the message.",
		parameters: {
			type: "object",
			required: ["kind", "message"],
			properties: {
				kind: { type: "string", enum: [...END_TURN_KINDS], description: "How the turn ends" },
				message: { type: "string", description: "Your whole final reply, in Markdown" },
				document: {
					type: "string",
					description: "ask only: your Markdown plan file in the working directory. Each fenced ```question block in it holds one question as JSON { id, type, question, options?, recommended? }. Put a screenshot in it as a Markdown image, ![caption](shot.png), with the path relative to the plan file; your owner sees it in place. Give either document or questions.",
				},
				questions: {
					type: "object",
					description: "ask only: a form with no plan, in the shape { title?, description?, questions: [{ id, type, question, options?, recommended?, media? }] }. Give either document or questions.",
				},
			},
		} as const,
		executionMode: "sequential",
		async execute(_toolCallId, params) {
			const { kind, message, document, questions } = endTurnArgs(params);
			const ask = [
				...(document === undefined ? [] : ["--document", document]),
				...(questions === undefined ? [] : ["--questions", questions]),
			];
			const result = await run(["end-turn", "--kind", kind, "--message", message, ...ask, "--json"]);
			if (result.code !== 0) throw new Error(refusal(result));
			const receipt = ended(result.stdout);
			return {
				content: [{ type: "text", text: receipt.note }],
				details: { kind, ...(receipt.ask ? { ask: receipt.ask } : {}) },
				terminate: true,
			};
		},
		// The message is the reply, so it reads as one, not as tool arguments.
		renderCall(args, theme) {
			const { kind, message } = (args ?? {}) as { kind?: unknown; message?: unknown };
			const label = typeof kind === "string" && kind in LABELS ? LABELS[kind as EndTurnKind] : "End turn";
			const view = new Container();
			view.addChild(new Text(theme.fg("toolTitle", theme.bold(label)), 0, 0));
			if (typeof message === "string" && message) view.addChild(new Markdown(message, 0, 0, getMarkdownTheme()));
			return view;
		},
		renderResult(result, _options, theme, context) {
			if (!context.isError) return new Text("", 0, 0);
			const text = result.content[0];
			return new Text(theme.fg("error", text?.type === "text" ? text.text : "end_turn was refused"), 0, 0);
		},
	});
}
