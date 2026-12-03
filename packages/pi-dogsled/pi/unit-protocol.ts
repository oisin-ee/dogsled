import type { ReleaseMarker } from "./todo/src/wasm.ts";
import type { TaskProviderV1 } from "./todo/src/provider-contract.ts";

export interface UnitRef { sessionId: string; unitId: string; revision: number; contractEntryId: string }
export interface Execution { executor: string; ownerId: string; requestId: string }
export interface Binding { contract: UnitRef; execution: Execution; exportDigest: string }
export interface Exported { version: number; provider: string; contract: { ref: UnitRef; scope: { repositoryId: string } }; digest: string; [key: string]: unknown }
export interface Prepared { execution: Execution; binding: Binding; exported: Exported }
export interface Receipt { version: number; execution: Execution; unitRef: UnitRef; digest: string; localSessionId: string; seal: { entryId: string; disposition: "completed" | "abandoned" } | null }
export type Result = { ok: true; value: unknown } | { ok: false; error: { code: string; message: string } };
export type TaskProvider = TaskProviderV1;
export type Placement = { host?: string; branch?: string; base?: string };
export function record(value: unknown): value is Record<string, unknown> { return typeof value === "object" && value !== null && !Array.isArray(value); }
function text(value: unknown): value is string { return typeof value === "string" && value.trim().length > 0; }
export function reference(value: unknown): value is UnitRef {
	return record(value) && text(value.sessionId) && text(value.unitId) && Number.isSafeInteger(value.revision) && Number(value.revision) > 0 && text(value.contractEntryId);
}
export function execution(value: unknown): value is Execution {
	return record(value) && value.executor === "dogsled" && text(value.ownerId) && text(value.requestId);
}
export function sameRef(a: UnitRef, b: UnitRef): boolean {
	return a.sessionId === b.sessionId && a.unitId === b.unitId && a.revision === b.revision && a.contractEntryId === b.contractEntryId;
}
export function sameExecution(a: Execution, b: Execution): boolean {
	return a.executor === b.executor && a.ownerId === b.ownerId && a.requestId === b.requestId;
}
export interface Custody { itemId: string; claimId: string; revision: number; recipient: string }
/** A settlement as the server delivers it: the unchanged provider event, and the custody it was delivered under. */
export interface Delivery { custody?: Custody; settlement: Record<string, unknown> }
export function custody(value: unknown): value is Custody {
	return record(value) && text(value.itemId) && text(value.claimId) && Number.isSafeInteger(value.revision) && Number(value.revision) > 0 && text(value.recipient);
}
/** Decode a settlement delivery. The envelope and its custody reference are validated apart from the provider event.
 * A settlement without an envelope is the older, un-enveloped form. */
export function decodeDelivery(value: unknown): Delivery {
	if (!record(value)) throw new Error("LAUNCH_UNRESOLVED: invalid settlement identity");
	if (!("custody" in value) && !("settlement" in value)) return { settlement: value };
	if (value.version !== 1) throw new Error("LAUNCH_UNRESOLVED: unknown delivery version");
	if (!custody(value.custody)) throw new Error("LAUNCH_UNRESOLVED: malformed delivery custody");
	if (!record(value.settlement)) throw new Error("LAUNCH_UNRESOLVED: malformed delivery settlement");
	return { custody: value.custody, settlement: value.settlement };
}
/** Send only the provider's assertion; Dogsled owns the release evidence. */
export function releaseInput({ execution, binding, disposition }: ReleaseMarker): string {
	return JSON.stringify({ version: 1, execution, binding, disposition });
}
export function releaseAcknowledged(value: unknown): boolean {
	if (record(value)) {
		if (value.state === "acknowledged") return true;
		if (value.state === "pending" && text(value.reason)) return false;
	}
	throw new Error("invalid unit release response");
}

/** The settlement acknowledgement: the original execution, the event, and the custody it was delivered under. */
export interface Acknowledgement { execution: Execution; eventId: string; custody?: Custody }
export function acknowledgement(owner: Execution, eventId: string, custody?: Custody): Acknowledgement {
	return custody ? { execution: owner, eventId, custody } : { execution: owner, eventId };
}
/** The origin reference of one settlement event: the bound contract, or the refused origin. */
export function settlementOrigin(value: Record<string, unknown>): UnitRef | undefined {
	if (record(value.binding) && reference(value.binding.contract)) return value.binding.contract;
	if (reference(value.origin)) return value.origin;
	return undefined;
}
/** The execution that owns one settlement event: the bound execution, or the refused execution. */
export function settlementExecution(value: Record<string, unknown>): Execution | undefined {
	if (record(value.binding) && execution(value.binding.execution)) return value.binding.execution;
	if (execution(value.execution)) return value.execution;
	return undefined;
}
export function binding(value: unknown): value is Binding {
	return record(value) && reference(value.contract) && execution(value.execution) && typeof value.exportDigest === "string" && /^[a-f0-9]{64}$/.test(value.exportDigest);
}
export function exported(value: unknown): value is Exported {
	return record(value) && value.version === 1 && value.provider === "pi-todo" && record(value.contract)
		&& reference(value.contract.ref) && record(value.contract.scope) && text(value.contract.scope.repositoryId)
		&& typeof value.digest === "string" && /^[a-f0-9]{64}$/.test(value.digest);
}
export function prepared(value: unknown): value is Prepared {
	return record(value) && execution(value.execution) && binding(value.binding) && exported(value.exported)
		&& sameExecution(value.execution, value.binding.execution) && sameRef(value.binding.contract, value.exported.contract.ref)
		&& value.binding.exportDigest === value.exported.digest;
}
export function receipt(value: unknown): value is Receipt {
	return record(value) && value.version === 1 && execution(value.execution) && reference(value.unitRef)
		&& typeof value.digest === "string" && /^[a-f0-9]{64}$/.test(value.digest) && text(value.localSessionId)
		&& (value.seal === null || (record(value.seal) && text(value.seal.entryId) && ["completed", "abandoned"].includes(String(value.seal.disposition))));
}
export function unwrap(result: Result): unknown {
	if (!record(result) || typeof result.ok !== "boolean") throw new Error("PROVIDER_UNAVAILABLE: invalid capability result");
	if (!result.ok) throw new Error(`${result.error.code}: ${result.error.message}`);
	return result.value;
}
export function unitInput(input: Record<string, unknown>): { id: string; placement: Placement; retry: boolean } {
	if (Object.keys(input).some(key => !["unit", "host", "branch", "base", "retry"].includes(key)) || !record(input.unit)
		|| Object.keys(input.unit).length !== 1 || !text(input.unit.id)) throw new Error("REQUEST_CONFLICT: unit spawn cannot include a brief, profile, cwd, or prepared envelope");
	const placement: Placement = {};
	for (const key of ["host", "branch", "base"] as const) {
		if (input[key] === undefined) continue;
		if (!text(input[key])) throw new Error(`REQUEST_CONFLICT: ${key} must be a nonempty string`);
		placement[key] = input[key];
	}
	if (placement.base && !placement.branch) throw new Error("REQUEST_CONFLICT: base requires branch");
	if (input.retry !== undefined && typeof input.retry !== "boolean") throw new Error("REQUEST_CONFLICT: retry must be a boolean");
	return { id: input.unit.id, placement, retry: input.retry === true };
}

/** Clone transport is not repository identity. Keep path case; do not accept local paths. */
export function repositoryIdentity(origin: string): string {
	const value = origin.trim();
	const scp = value.includes("://") ? null : /^(?:[^/@:\s]+@)?(?<host>[^/:\s]+):(?<path>[^\s]+)$/.exec(value);
	const url = new URL(scp?.groups ? `ssh://${scp.groups["host"]}/${scp.groups["path"]}` : value);
	const path = url.pathname.replace(/^\//, "").replace(/\/$/, "").replace(/\.git$/, "");
	if (!["ssh:", "https:", "http:", "git:"].includes(url.protocol) || !url.hostname || !path || url.search || url.hash
		|| path.split("/").some(part => !part || part === "." || part === "..")) throw new Error("REQUEST_CONFLICT: origin must identify a remote repository host/path");
	return `${url.hostname.toLowerCase()}/${path}`;
}
