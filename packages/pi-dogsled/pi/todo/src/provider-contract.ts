import type {
  ActiveUnit,
  ClaimResult,
  ExecutionRef,
  ImportReceipt,
  ReleaseMarker,
  SettlementResult,
  TaskBinding,
  UnitContract,
  UnitRef,
} from "./wasm.ts";
import type { Immutable } from "./delta.ts";

/** Stable extension-only result envelope. */
type Result<Value> =
  | { readonly ok: true; readonly value: Value }
  | { readonly ok: false; readonly error: { readonly code: string; readonly message: string } };
/** Wire acknowledgements use explicit null for an unsealed import. */
type ImportAcknowledgement = Omit<ImportReceipt, "seal"> & {
  readonly seal: ImportReceipt["seal"] | null;
};
/** Capability acquisition does not expose a model-facing tool. */
interface TaskProviderV1 {
  readonly inspect: (id: string) => Result<UnitContract>;
  readonly claim: (input: unknown) => Result<ClaimResult>;
  readonly renew: (id: string, attempted: number) => Result<UnitRef>;
  readonly settle: (input: unknown) => Result<SettlementResult>;
  readonly releasable: () => Result<ReleaseMarker[]>;
  readonly acknowledgeRelease: (
    execution: Readonly<ExecutionRef>,
    binding: Immutable<TaskBinding>,
  ) => Result<boolean>;
  /** Records a binding this provider gave up before release markers existed. */
  readonly adoptRelease: (binding: Immutable<TaskBinding>) => Result<boolean>;
  readonly active: () => Result<ActiveUnit | null>;
  readonly imported: () => Result<ImportAcknowledgement | null>;
}

export type { ImportAcknowledgement, Result, TaskProviderV1 };
