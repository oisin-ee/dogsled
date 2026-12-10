import type { Static } from "typebox";
import { StringEnum } from "@earendil-works/pi-ai";
import { Type } from "typebox";
import { checkoutIdentity } from "./repository.ts";

// $defs keys are wire names: each reference repeats one, and the declaration budget is 2000 chars.
const contractKey = "c",
  leafKey = "l",
  stringsKey = "s",
  description = Type.String(),
  optionalString = Type.Optional(Type.String()),
  repositoryId = Type.Optional(
    Type.String({ description: "host/owner/name; omit it to use the checkout origin" }),
  ),
  strings = Type.Immutable(Type.Array(Type.String())),
  stringsRef = Type.Unsafe<Static<typeof strings>>(Type.Ref(`#/$defs/${stringsKey}`)),
  scope = Type.Immutable(
    Type.Object({
      generates: stringsRef,
      owns: stringsRef,
      reads: stringsRef,
      repositoryId,
    }),
  ),
  self = Type.Object({ kind: Type.Literal("self") }),
  worker = Type.Object({ kind: Type.Literal("worker"), profile: Type.String() }),
  assignment = Type.Union([self, worker]),
  command = Type.Object({
    argv: stringsRef,
    cwd: Type.String(),
    expected: Type.String(),
    kind: Type.Literal("command"),
  }),
  review = Type.Object({
    artifact: Type.String(),
    criterion: Type.String(),
    kind: Type.Literal("review"),
  }),
  acceptance = Type.Union([command, review]),
  contract = Type.Immutable(
    Type.Object({
      acceptance: Type.Optional(acceptance),
      assignment: Type.Optional(assignment),
      deliverable: optionalString,
      dependsOn: Type.Optional(stringsRef),
      scope: Type.Optional(scope),
    }),
  ),
  contractRef = Type.Unsafe<Static<typeof contract>>(Type.Ref(`#/$defs/${contractKey}`)),
  draft = Type.Immutable(
    Type.Object(
      {
        content: Type.String(),
        contract: Type.Optional(contractRef),
        description: Type.Optional(description),
        key: optionalString,
      },
      { additionalProperties: false },
    ),
  ),
  leaf = Type.Union([Type.String(), draft]),
  leafRef = Type.Unsafe<Static<typeof leaf>>(Type.Ref(`#/$defs/${leafKey}`)),
  subtasks = Type.Immutable(Type.Array(leafRef)),
  outcome = Type.Immutable(
    Type.Object(
      { content: Type.String(), description: Type.Optional(description), subtasks },
      { additionalProperties: false },
    ),
  ),
  item = Type.Union([leafRef, outcome]),
  items = Type.Immutable(Type.Array(item)),
  parameters = Type.Immutable(
    Type.Object(
      {
        contract: Type.Optional(contractRef),
        description: Type.Optional(description),
        evidence: optionalString,
        items: Type.Optional(items),
        op: StringEnum(["init", "start", "done", "drop", "append", "view", "update"] as const),
        parent: optionalString,
        start: optionalString,
        task: optionalString,
      },
      {
        $defs: { [contractKey]: contract, [leafKey]: leaf, [stringsKey]: strings },
        additionalProperties: false,
      },
    ),
  );

interface RepositoryRequest {
  readonly params: TodoParams;
  readonly repositoryId: string | undefined;
}

type Origin = (cwd: string) => Promise<string | undefined>;
type TodoParams = Static<typeof parameters>;
type Contract = NonNullable<TodoParams["contract"]>;
type Item = NonNullable<TodoParams["items"]>[number];
type Leaf = Exclude<Item, { readonly subtasks: unknown }>;

type Identity = () => Promise<string | undefined>;

const completeContract = async (authored: Contract, identity: Identity): Promise<Contract> => {
    if (authored.scope === undefined) {
      if (authored.assignment?.kind !== "worker") {
        await identity();
      }
      return authored;
    }
    if (authored.scope.repositoryId !== undefined) {
      return authored;
    }
    const id = await identity();
    if (id === undefined) {
      throw new Error(
        "CONTRACT_INCOMPLETE: scope.repositoryId is required outside a checkout with an origin remote",
      );
    }
    return Object.assign({}, authored, {
      scope: Object.assign({}, authored.scope, { repositoryId: id }),
    });
  },
  fillItems = async (entries: readonly Item[], identity: Identity): Promise<readonly Item[]> => {
    const fillLeaf = async (entry: Leaf): Promise<Leaf> => {
        if (typeof entry === "string" || entry.contract === undefined) {
          await identity();
          return entry;
        }
        return Object.assign({}, entry, {
          contract: await completeContract(entry.contract, identity),
        });
      },
      fillItem = async (entry: Item): Promise<Item> => {
        if (typeof entry !== "string" && "subtasks" in entry) {
          return Object.assign({}, entry, {
            subtasks: await Promise.all(entry.subtasks.map(fillLeaf)),
          });
        }
        return fillLeaf(entry);
      };
    return Promise.all(entries.map(fillItem));
  },
  /**
   * Resolves the current checkout once, only when this operation needs it.
   * @param {TodoParams} params Validated tool arguments.
   * @param {Origin} origin Checkout origin lookup.
   * @param {string} cwd Current checkout.
   * @returns {Promise<RepositoryRequest>} Resolved arguments and trusted identity for solo leaves.
   */
  withRepository = async (
    params: TodoParams,
    origin: Origin,
    cwd: string,
  ): Promise<RepositoryRequest> => {
    const cache: { lookup?: Promise<string | undefined> } = {},
      read = async (): Promise<string | undefined> => {
        const remote = await origin(cwd);
        return remote === undefined ? undefined : checkoutIdentity(remote);
      },
      identity: Identity = async () => (cache.lookup ??= read());
    let resolved = params;
    if ((params.op === "init" || params.op === "append") && params.items !== undefined) {
      resolved = Object.assign({}, params, { items: await fillItems(params.items, identity) });
    } else if (params.op === "update" && params.contract !== undefined) {
      resolved = Object.assign({}, params, {
        contract: await completeContract(params.contract, identity),
      });
    }
    if (params.op === "start" || (params.op !== "init" && params.start !== undefined)) {
      await identity();
    }
    return { params: resolved, repositoryId: await cache.lookup };
  };

export { parameters, withRepository };
export type { Origin };
