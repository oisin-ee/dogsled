import assert from "node:assert/strict";
import { test } from "node:test";
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";
import { registerEndTurn } from "./end-turn.ts";

type Result = { code: number; stdout: string; stderr: string };

function tool(result: Result) {
	const calls: string[][] = [];
	let registered: any;
	const api = { registerTool(definition: unknown) { registered = definition; } };
	registerEndTurn(api as unknown as ExtensionAPI, async args => { calls.push(args); return result; });
	return { calls, execute: (params: unknown) => registered.execute("call", params) as Promise<{ content: { text: string }[]; terminate?: boolean }> };
}

test("ask sends its form to dogsled and reads back dogsled's note", async () => {
	const note = "Turn ended. Your owner answers the form on the portal, and the answer comes to your inbox. Write nothing more.";
	const r = tool({ code: 0, stdout: JSON.stringify({ kind: "ask", question: "q1", note }), stderr: "" });
	const form = { title: "Pick", questions: [{ id: "q", type: "single", question: "Which?", options: ["A", "B"] }] };
	const result = await r.execute({ kind: "ask", message: "Which one?", questions: form });
	assert.deepEqual(r.calls.at(-1), ["end-turn", "--kind", "ask", "--message", "Which one?", "--questions", JSON.stringify(form), "--json"]);
	assert.equal(result.content[0]?.text, note);
	assert.equal(result.terminate, true);
});

test("ask sends its plan document to dogsled and keeps the ask id in the receipt", async () => {
	const note = "Turn ended. Your owner sees the ask on the portal, and the outcome comes to your inbox. Write nothing more.";
	const r = tool({ code: 0, stdout: JSON.stringify({ kind: "ask", ask: "a1", note }), stderr: "" });
	const result = await r.execute({ kind: "ask", message: "Plan ready.", document: "plans/plan.md" }) as { content: { text: string }[]; details: unknown };
	assert.deepEqual(r.calls.at(-1), ["end-turn", "--kind", "ask", "--message", "Plan ready.", "--document", "plans/plan.md", "--json"]);
	assert.equal(result.content[0]?.text, note);
	assert.deepEqual(result.details, { kind: "ask", ask: "a1" });
});

test("a refused call shows the reason dogsled wrote to stdout", async () => {
	const reason = "end_turn ask needs questions: the form your owner answers on the portal";
	const r = tool({ code: 2, stdout: `${JSON.stringify({ error: reason, deadline: false })}\n`, stderr: "" });
	await assert.rejects(r.execute({ kind: "ask", message: "Which one?" }), (error: Error) => error.message === reason);
});
