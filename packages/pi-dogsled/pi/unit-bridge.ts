import type { ExtensionAPI, ExtensionContext, ToolCallEvent, ToolCallEventResult, SessionStartEvent } from "@earendil-works/pi-coding-agent";
import { type TaskProvider, acknowledgement, decodeDelivery, execution, prepared, record, reference, releaseAcknowledged, releaseInput, repositoryIdentity, sameExecution, sameRef, settlementExecution, settlementOrigin, unitInput, unwrap, type Execution, type Prepared, type UnitRef } from "./unit-protocol.ts";
import { UnitWorker, type UnitExec } from "./unit-worker.ts";

interface Invocation { origin: UnitRef; execution?: Execution; cwd: string; prepared?: Prepared; ended: boolean }
const SPAWN = "mcp__dogsled__spawn";

/** Execution bookkeeping stays in Dogsled; the task provider owns all task state. */
export class UnitBridge {
	private readonly calls = new Map<string, Invocation>();
	private epoch = 0;
	private draining: Promise<void> | undefined;
	private recovery: Promise<void> | undefined;
	private recovered = false;
	private releasing = Promise.resolve();
	private adoptedEpoch = -1;
	private warnedOldBinary = false;
	private readonly worker: UnitWorker;
	private readonly exec: UnitExec;
	private readonly pi: Pick<ExtensionAPI, "exec" | "getFlag" | "registerFlag">;
	private readonly tasks: () => TaskProvider | undefined;
	constructor(pi: Pick<ExtensionAPI, "exec" | "getFlag" | "registerFlag">, binary: string, tasks: () => TaskProvider | undefined) {
		this.pi = pi;
		this.tasks = tasks;
		this.exec = async (args, cwd) => {
			const result = await pi.exec(binary, args, cwd === undefined ? undefined : { cwd });
			if (result.code === 0) return JSON.parse(result.stdout);
			// Cancel exits 2 for an already admitted ticket, but still returns its receipt.
			if (args[0] === "cancel" && result.code === 2 && result.stdout.trim()) {
				const receipt: unknown = JSON.parse(result.stdout);
				if (record(receipt) && receipt.status === "too_late") return receipt;
			}
			throw new Error(`dogsled ${args.slice(0, 2).join(" ")} failed: ${result.stderr.trim() || result.stdout.trim() || result.code}`);
		};
		this.worker = new UnitWorker(pi, this.exec, tasks);
	}
	start(reason: SessionStartEvent["reason"] = "startup", ctx?: ExtensionContext): Promise<void> | undefined {
		this.epoch++;
		this.recovered = false;
		this.releasing = Promise.resolve();
		this.warnedOldBinary = false;
		this.worker.start(reason);
		return ctx ? this.release(ctx) : undefined;
	}
	stop(): void { this.epoch++; }
	guard(ctx: ExtensionContext): boolean { return this.worker.guard(ctx); }

	/** Startup handlers have completed before this boundary; no registration-order race. */
	ready(ctx: ExtensionContext): Promise<void> {
		if (this.recovered || !this.tasks()) return Promise.resolve();
		if (this.recovery) return this.recovery;
		const epoch = this.epoch;
		this.recovery = this.resume(ctx).then(() => { if (epoch === this.epoch) this.recovered = true; }).finally(() => { this.recovery = undefined; });
		return this.recovery;
	}

	/** A completed runtime startup establishes that untracked prior invocations cannot execute here. */
	async resume(ctx: ExtensionContext): Promise<void> {
		if (!this.tasks()) return;
		const epoch = this.epoch, session = ctx.sessionManager.getSessionId();
		const pending = await this.exec(["unit", "prepared"], ctx.cwd);
		if (!Array.isArray(pending)) throw new Error("LAUNCH_UNRESOLVED: prepared listing returned no list");
		for (const item of pending) {
			this.current(epoch, session, ctx);
			if (!record(item) || !execution(item.execution) || !reference(item.origin) || typeof item.toolCallId !== "string") throw new Error("LAUNCH_UNRESOLVED: invalid preparation identity");
			if (item.origin.sessionId !== session) continue;
			const executionRef = item.execution, origin = item.origin;
			if (this.hasActiveCall(origin)) continue;
			await this.exec(["unit", "abandon-prepared", "--input", JSON.stringify({ execution: executionRef })], ctx.cwd);
		}
		await this.drain(ctx);
	}

	async call(event: ToolCallEvent, ctx: ExtensionContext): Promise<ToolCallEventResult | undefined> {
		const input: unknown = event.input;
		if ((event.toolName === "end_turn" || event.toolName === "mcp__dogsled__end_turn") && record(input) && input.kind === "done") {
			try { this.worker.requireSeal(ctx); }
			catch (error) { return { block: true, reason: String(error) }; }
			return;
		}
		if (event.toolName !== SPAWN) return;
		if (!record(input)) return { block: true, reason: "REQUEST_CONFLICT: spawn input must be an object" };
		try {
			if ("preparedUnit" in input) {
				const owned = this.calls.get(event.toolCallId)?.prepared;
				if (!owned || Object.keys(input).length !== 1 || JSON.stringify(owned) !== JSON.stringify(input.preparedUnit)) {
					throw new Error("REQUEST_CONFLICT: preparedUnit is reserved for this invocation's mechanical handoff");
				}
				return;
			}
			if (!("unit" in input)) return;
			const request = unitInput(input), epoch = this.epoch, session = ctx.sessionManager.getSessionId();
			await this.ready(ctx);
			const currentSession = () => this.current(epoch, session, ctx);
			currentSession();
			if (request.retry && this.tasks()) await this.retry(request.id, ctx, currentSession);
			currentSession();
			const provider = this.tasks();
			if (!provider) throw new Error("PROVIDER_UNAVAILABLE: pi-todo capability is unavailable or ambiguous");
			const contract = unwrap(provider.inspect(request.id));
			if (!record(contract) || !reference(contract.ref) || !record(contract.scope) || typeof contract.scope.repositoryId !== "string") {
				throw new Error("PROVIDER_UNAVAILABLE: invalid inspected contract");
			}
			if (contract.ref.sessionId !== session) throw new Error("STALE_ORIGIN: task belongs to another session");
			let expected: string;
			try {
				const origin = await this.pi.exec("git", ["remote", "get-url", "origin"], { cwd: ctx.cwd });
				if (origin.code !== 0) throw new Error("git remote get-url origin failed");
				expected = repositoryIdentity(origin.stdout);
			} catch {
				throw new Error("REQUEST_CONFLICT: cannot read the checkout origin as a repository identity");
			}
			const given = contract.scope.repositoryId;
			if (expected !== given) throw new Error(
				`REQUEST_CONFLICT: scope.repositoryId is ${JSON.stringify(given)}, but the checkout origin is ${JSON.stringify(expected)}; update the unit with that value, or omit repositoryId`,
			);
			this.current(epoch, session, ctx);
			// Retain the origin before I/O: prepare may persist while its response is lost.
			const invocation: Invocation = { origin: contract.ref, cwd: ctx.cwd, ended: false };
			this.calls.set(event.toolCallId, invocation);
			const result = await this.exec(["unit", "prepare", "--input", JSON.stringify({ origin: contract.ref, placement: request.placement }), "--tool-call-id", event.toolCallId], ctx.cwd);
			if (!execution(result)) throw new Error("LAUNCH_UNRESOLVED: prepare returned invalid execution");
			invocation.execution = result;
			this.current(epoch, session, ctx);
			// Reacquire after I/O so shutdown and ownership changes cannot revive old authority.
			const current = this.tasks();
			if (!current) throw new Error("PROVIDER_UNAVAILABLE: task provider disappeared before claim");
			const claim = unwrap(current.claim({ expected: contract.ref, execution: result }));
			const enriched = record(claim) ? { execution: result, binding: claim.binding, exported: claim.exported } : null;
			if (!prepared(enriched) || !sameRef(enriched.binding.contract, contract.ref) || !sameExecution(enriched.execution, result)) throw new Error("PROVIDER_UNAVAILABLE: claim returned mismatched export");
			invocation.prepared = enriched;
			for (const key of Object.keys(input)) delete input[key];
			input.preparedUnit = enriched;
			return;
		} catch (error) {
			// This hook never committed. Its own failure proves this invocation did not launch.
			const invocation = this.calls.get(event.toolCallId);
			if (invocation?.execution) { invocation.ended = true; await this.recover(event.toolCallId, invocation, ctx); }
			return { block: true, reason: String(error) };
		}
	}

	private hasActiveCall(origin: UnitRef): boolean {
		return [...this.calls.values()].some(call => !call.ended && sameRef(call.origin, origin));
	}

	private async retry(unitId: string, ctx: ExtensionContext, current: () => void): Promise<void> {
		const sessionId = ctx.sessionManager.getSessionId();
		await this.drain(ctx);
		current();
		const latest = await this.exec(["unit", "latest", "--input", JSON.stringify({ unitId, sessionId })], ctx.cwd);
		current();
		if (latest === null) return;
		if (!record(latest) || !execution(latest.execution) || !reference(latest.origin)
			|| latest.origin.unitId !== unitId || latest.origin.sessionId !== sessionId) {
			throw new Error("LAUNCH_UNRESOLVED: invalid latest attempt identity");
		}
		const { execution: earlier, origin, phase, ticket } = latest;
		const id = earlier.requestId;
		switch (phase) {
			case "queued": {
				if (typeof ticket !== "string" || ticket.trim() === "") throw new Error(
					`LAUNCH_UNRESOLVED: request ${id} has no queue ticket`,
				);
				const result = await this.exec(["cancel", ticket, "--json"], ctx.cwd);
				current();
				if (record(result) && result.status === "too_late") throw new Error(
					`REQUEST_CONFLICT: request ${id} admitted; use send or close for ${id}`,
				);
				if (!record(result) || result.status !== "cancelled") throw new Error(
					`LAUNCH_UNRESOLVED: cancellation not confirmed for request ${id}`,
				);
				await this.drain(ctx);
				if (result.outcome !== "not_started") throw new Error(
					`LAUNCH_UNRESOLVED: cancellation did not prove request ${id} stopped; check with dogsled unit observe`,
				);
				break;
			}
			case "prepared":
				if (this.hasActiveCall(origin)) throw new Error(
					`REQUEST_CONFLICT: another spawn of this unit is in progress (request ${id})`,
				);
				await this.exec(["unit", "abandon-prepared", "--input", JSON.stringify({ execution: earlier })], ctx.cwd);
				current();
				await this.drain(ctx);
				break;
			case "returned": case "stopped": case "not_started":
				break;
			case "running": case "launching": case "unresolved": {
				const observe = phase === "running" ? "" : "; check with dogsled unit observe";
				throw new Error(`REQUEST_CONFLICT: request ${id} is ${phase}; use send ${id} or close ${id}${observe}`);
			}
			default:
				throw new Error(`LAUNCH_UNRESOLVED: unknown phase for request ${id}`);
		}
		current();
		const provider = this.tasks();
		if (!provider) throw new Error("PROVIDER_UNAVAILABLE: task provider disappeared before renewal");
		const renewed = provider.renew(unitId, origin.revision);
		if (!renewed.ok && renewed.error.code === "UNIT_ALREADY_BOUND") throw new Error(
			`${renewed.error.message}; retry after the settlement for request ${id} arrives`,
		);
		unwrap(renewed);
	}

	private isCurrent(epoch: number, session: string, ctx: ExtensionContext): boolean {
		return epoch === this.epoch && session === ctx.sessionManager.getSessionId() && !ctx.signal?.aborted;
	}
	private current(epoch: number, session: string, ctx: ExtensionContext): void {
		if (!this.isCurrent(epoch, session, ctx)) throw new Error("STALE_ORIGIN: session changed or invocation aborted during handoff");
	}
	async ended(id: string, ctx: ExtensionContext): Promise<void> {
		const invocation = this.calls.get(id);
		if (!invocation) return;
		invocation.ended = true;
		await this.recover(id, invocation, ctx);
	}
	private async recover(id: string, invocation: Invocation, ctx: ExtensionContext): Promise<void> {
		try {
			if (!invocation.ended) return;
			if ([...this.calls.values()].some(other => other !== invocation && !other.ended && sameRef(other.origin, invocation.origin))) return;
			if (!invocation.execution) {
				const pending = await this.exec(["unit", "prepared"], invocation.cwd);
				if (!Array.isArray(pending)) throw new Error("LAUNCH_UNRESOLVED: invalid prepared listing");
				for (const item of pending) {
					if (!record(item) || !execution(item.execution) || !reference(item.origin) || typeof item.toolCallId !== "string") throw new Error("LAUNCH_UNRESOLVED: invalid preparation identity");
					// Prepare deduplicates by full origin and retains the first invocation ID on retries.
					if (sameRef(item.origin, invocation.origin)) invocation.execution = item.execution;
				}
				if (!invocation.execution) { this.calls.delete(id); await this.drain(ctx); return; }
			}
			const state = await this.exec(["unit", "observe", "--input", JSON.stringify({ execution: invocation.execution })], invocation.cwd);
			if (!record(state) || !execution(state.execution) || !sameExecution(state.execution, invocation.execution)) throw new Error("LAUNCH_UNRESOLVED: invalid observation");
			if (state.phase === "prepared" && invocation.ended) {
				await this.exec(["unit", "abandon-prepared", "--input", JSON.stringify({ execution: invocation.execution })], invocation.cwd);
			} else if (state.phase === "prepared") return;
			this.calls.delete(id);
			await this.drain(ctx);
		} catch (error) {
			// Unknown outcome keeps the durable claim and in-memory recovery intent.
			ctx.ui.notify(`Dogsled unit recovery pending: ${String(error)}`, "warning");
		}
	}

	/** Serialize passes so a close that happens during delivery gets a fresh provider read. */
	release(ctx: ExtensionContext, adopt = false): Promise<void> {
		const epoch = this.epoch, session = ctx.sessionManager.getSessionId();
		const current = () => this.isCurrent(epoch, session, ctx);
		const report = (error: unknown) => { if (current()) ctx.ui.notify(`Dogsled unit release pending: ${String(error)}`, "warning"); };
		this.releasing = this.releasing.then(async () => {
			if (!current()) return;
			const provider = this.tasks();
			if (!provider) return;
			if (adopt && this.adoptedEpoch !== epoch && !(await this.adopt(provider, session, ctx, current, report))) return;
			const markers = provider.releasable();
			if (!markers.ok) throw new Error(markers.error.message);
			for (const marker of markers.value) {
				if (!current()) return;
				let acknowledged: boolean;
				try {
					acknowledged = releaseAcknowledged(await this.exec(["unit", "release", "--input", releaseInput(marker)], ctx.cwd));
				} catch (error) {
					if (!current()) return;
					if (error instanceof Error && /^dogsled unit release failed: error: unrecognized subcommand 'release'(?:\r?\n|$)/.test(error.message)) {
						if (!this.warnedOldBinary) {
							this.warnedOldBinary = true;
							ctx.ui.notify("dogsled is older than the provider; upgrade it to release finished units", "warning");
						}
						return;
					}
					report(error);
					continue;
				}
				if (!current()) return;
				if (acknowledged) {
					const owner = this.tasks();
					if (!owner) return;
					const result = owner.acknowledgeRelease(marker.execution, marker.binding);
					if (!result.ok) report(result.error.message);
				}
			}
		}).catch(report);
		return this.releasing;
	}

	/**
	 * Bindings this session gave up before release markers existed have no marker. Once per
	 * start, after the owner's first settlement drain, ask Dogsled which of this owner's
	 * bindings still await release; the provider records a marker only for a unit that no
	 * longer holds that exact binding.
	 */
	private async adopt(provider: TaskProvider, session: string, ctx: ExtensionContext, current: () => boolean, report: (error: unknown) => void): Promise<boolean> {
		let awaiting: unknown;
		try {
			awaiting = await this.exec(["unit", "awaiting-release"], ctx.cwd);
		} catch (error) {
			if (!current()) return false;
			// An older dogsled has no such query; release markers still flow.
			if (!(error instanceof Error && /^dogsled unit awaiting-release failed: error: unrecognized subcommand/.test(error.message))) report(error);
			this.adoptedEpoch = this.epoch;
			return true;
		}
		if (!current()) return false;
		this.adoptedEpoch = this.epoch;
		if (!Array.isArray(awaiting)) return true;
		for (const binding of awaiting) {
			if (!record(binding) || !record(binding.contract) || binding.contract.sessionId !== session) continue; // Another session owns it.
			const result = provider.adoptRelease(binding as Parameters<TaskProvider["adoptRelease"]>[0]);
			if (!result.ok && !result.error.message.startsWith("UNIT_NOT_FOUND")) report(result.error.message);
		}
		return true;
	}

	/** Provider settlement acknowledgements are independent of inbox text acknowledgements. */
	drain(ctx: ExtensionContext): Promise<void> {
		if (this.draining) return this.draining;
		const epoch = this.epoch, session = ctx.sessionManager.getSessionId();
		this.draining = (async () => {
			if (!this.tasks()) return;
			const pending = await this.exec(["unit", "settlements"], ctx.cwd);
			if (!Array.isArray(pending)) throw new Error("LAUNCH_UNRESOLVED: settlements returned no list");
			for (const event of pending) {
				if (epoch !== this.epoch) return;
				// The envelope and its custody reference are validated apart from the provider event.
				const delivery = decodeDelivery(event), settlement = delivery.settlement;
				if (typeof settlement.eventId !== "string") throw new Error("LAUNCH_UNRESOLVED: invalid settlement identity");
				const owner = settlementExecution(settlement);
				if (!owner) throw new Error("LAUNCH_UNRESOLVED: missing settlement execution");
				const origin = settlementOrigin(settlement);
				if (!origin) throw new Error("LAUNCH_UNRESOLVED: missing settlement origin");
				if (origin.sessionId !== session) continue; // Another session owns this result.
				const provider = this.tasks();
				if (!provider) return;
				const inspected = provider.inspect(origin.unitId);
				if (!inspected.ok) continue;
				const contract = inspected.value;
				if (!record(contract) || !reference(contract.ref) || !sameRef(contract.ref, origin)) continue; // Wrong branch or revision.
				this.current(epoch, session, ctx);
				const result = provider.settle(settlement);
				if (!result.ok) continue; // Wrong branch or revision stays pending in Dogsled.
				if (!record(result.value) || typeof result.value.applied !== "boolean") throw new Error("PROVIDER_UNAVAILABLE: invalid settlement acknowledgement");
				this.current(epoch, session, ctx);
				await this.exec(["unit", "ack-settlement", "--input", JSON.stringify(acknowledgement(owner, settlement.eventId, delivery.custody))], ctx.cwd);
			}
		})().finally(async () => {
			try {
				if (this.isCurrent(epoch, session, ctx)) await this.release(ctx, true);
			} finally {
				this.draining = undefined;
			}
		});
		return this.draining;
	}
	async settled(ctx: ExtensionContext): Promise<void> {
		for (const [id, invocation] of this.calls) {
			if (invocation.ended) await this.recover(id, invocation, ctx);
		}
		await this.worker.settled(ctx);
		await this.drain(ctx);
	}
}
