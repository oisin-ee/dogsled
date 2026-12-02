import type { Static } from "typebox";
import { StringEnum } from "@earendil-works/pi-ai";
import { Type } from "typebox";
import { repositoryIdentity } from "./repository.ts";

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

type Origin = (cwd: string) => Promise<string | undefined>;
type TodoParams = Static<typeof parameters>;
type Contract = NonNullable<TodoParams["contract"]>;
type Item = NonNullable<TodoParams["items"]>[number];
type Leaf = Exclude<Item, { readonly subtasks: unknown }>;

/**
 * Supplies the repository for authored scopes before core validation.
 * @param {TodoParams} params Validated tool arguments.
 * @param {Origin | undefined} origin Checkout origin lookup supplied by the executor.
 * @param {string} cwd Current checkout.
 * @returns {Promise<TodoParams>} Arguments with complete repository IDs.
 */
const withRepository = async (
  params: TodoParams,
  origin: Origin | undefined,
  cwd: string,
): Promise<TodoParams> => {
  let identity: Promise<string> | undefined = undefined;
  const readIdentity = async (): Promise<string> => {
      const remote = await origin?.(cwd);
      if (remote === undefined) {
        throw new Error(
          "CONTRACT_INCOMPLETE: scope.repositoryId is required outside a checkout with an origin remote",
        );
      }
      return repositoryIdentity(remote);
    },
    complete = async (authored: Contract): Promise<Contract> => {
      const { scope: paths } = authored;
      if (paths === undefined || paths.repositoryId !== undefined) {
        return authored;
      }
      identity ??= readIdentity();
      const resolved = Object.assign({}, paths, { repositoryId: await identity });
      return Object.assign({}, authored, { scope: resolved });
    },
    fillLeaf = async (entry: Leaf): Promise<Leaf> => {
      if (typeof entry === "string" || entry.contract === undefined) {
        return entry;
      }
      return Object.assign({}, entry, { contract: await complete(entry.contract) });
    },
    fillItem = async (entry: Item): Promise<Item> => {
      if (typeof entry !== "string" && "subtasks" in entry) {
        return Object.assign({}, entry, {
          subtasks: await Promise.all(entry.subtasks.map(fillLeaf)),
        });
      }
      return fillLeaf(entry);
    };
  if ((params.op === "init" || params.op === "append") && params.items !== undefined) {
    return Object.assign({}, params, { items: await Promise.all(params.items.map(fillItem)) });
  }
  if (params.op === "update" && params.contract !== undefined) {
    return Object.assign({}, params, { contract: await complete(params.contract) });
  }
  return params;
};

export { parameters, withRepository };
export type { Origin };
