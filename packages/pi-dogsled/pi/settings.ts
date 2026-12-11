// Live model settings use Pi's setters, independently of the activity protocol. The same
// publication lists the commands Pi runs from its prompt, for the portal's command menu.
import { getSupportedThinkingLevels } from "@earendil-works/pi-ai";
import type { ExtensionAPI, ExtensionContext } from "@earendil-works/pi-coding-agent";
import { sleep, type PortalClient } from "./portal-client.ts";

type Thinking = ReturnType<ExtensionAPI["getThinkingLevel"]>;
interface ModelRef {
  provider: string;
  id: string;
}
interface Evidence {
  session_file: string;
  session_id: string;
}
interface Command {
  name: string;
  description?: string;
  source: "extension" | "prompt" | "skill";
}
interface Settings {
  model: ModelRef | null;
  thinking: Thinking;
  models: { model: ModelRef; name: string; thinking: Thinking[]; scoped: boolean }[];
  commands: Command[];
}
interface Change {
  model?: ModelRef;
  thinking?: Thinking;
}
/** A request without a change asks for the current settings. */
interface Request {
  id: string;
  evidence: Evidence;
  change?: Change;
}
type Client = Pick<PortalClient, "json" | "events">;
const levels = new Set<string>(["off", "minimal", "low", "medium", "high", "xhigh", "max"]);
const record = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null;
const text = (value: unknown, max: number): value is string =>
  typeof value === "string" &&
  value.length > 0 &&
  Buffer.byteLength(value) <= max &&
  !/\p{Cc}/u.test(value);
const modelRef = (value: unknown): value is ModelRef =>
  record(value) && text(value["provider"], 256) && text(value["id"], 256);
const thinking = (value: unknown): value is Thinking =>
  typeof value === "string" && levels.has(value);

function request(value: unknown): value is Request {
  if (!record(value) || !text(value["id"], 128) || !record(value["evidence"])) return false;
  const evidence = value["evidence"],
    change = value["change"];
  if (!text(evidence["session_file"], 4096) || !text(evidence["session_id"], 1024)) return false;
  if (change === undefined) return true;
  return (
    record(change) &&
    (change["model"] === undefined || modelRef(change["model"])) &&
    (change["thinking"] === undefined || thinking(change["thinking"])) &&
    (change["model"] !== undefined || change["thinking"] !== undefined)
  );
}

/** Both the one-shot discovery process and live sessions use Pi's resolved model scope. */
function modelChoices(ctx: ExtensionContext): Settings["models"] {
  const choices: Settings["models"] = [];
  const seen = new Set<string>();
  function add(model: ReturnType<typeof ctx.modelRegistry.getAvailable>[number], scoped: boolean) {
    if (choices.length >= 1000 || !modelRef(model)) return;
    const key = JSON.stringify([model.provider, model.id]);
    if (seen.has(key)) return;
    seen.add(key);
    choices.push({
      model: { provider: model.provider, id: model.id },
      name: model.name.slice(0, 256),
      thinking: getSupportedThinkingLevels(model),
      scoped,
    });
  }
  for (const { model } of ctx.scopedModels) add(model, true);
  for (const model of ctx.modelRegistry.getAvailable()) add(model, false);
  return choices;
}

const sources = new Set<string>(["extension", "prompt", "skill"]);

/**
 * Pi's prompt runs these when a message starts with `/name`. Pi's built-in TUI commands are not
 * among them. Descriptions become one bounded line, because serve refuses control characters.
 * The list stays within 512 KiB, so it and the model list fit serve's 2 MiB settings body.
 */
function commands(pi: Pick<ExtensionAPI, "getCommands">): Command[] {
  const list: Command[] = [];
  const seen = new Set<string>();
  let bytes = 0;
  for (const command of pi.getCommands()) {
    if (list.length >= 500) break;
    if (
      !text(command.name, 256) ||
      /\s/u.test(command.name) ||
      !sources.has(command.source) ||
      seen.has(command.name)
    )
      continue;
    seen.add(command.name);
    const description = Array.from(
      (command.description ?? "").replace(/[\s\p{Cc}]+/gu, " ").trim(),
    )
      .slice(0, 300)
      .join("")
      .trim();
    bytes += Buffer.byteLength(command.name) + Buffer.byteLength(description) + 64;
    if (bytes > 512 * 1024) break;
    list.push({
      name: command.name,
      source: command.source,
      ...(description ? { description } : {}),
    });
  }
  return list;
}

type Api = Pick<ExtensionAPI, "setModel" | "setThinkingLevel" | "getThinkingLevel" | "getCommands">;

/** Called once when Pi agrees to quit for a restart, before it asks Pi to shut down. */
export type OnQuit = () => void;

/** One subscription and publication lifetime per native session. */
export class SessionSettings {
  private readonly controller = new AbortController();
  private publication: Promise<void> = Promise.resolve();
  private watching = false;
  private quitting = false;
  private readonly path: string;

  private readonly pi: Api;
  private readonly client: Client;
  private readonly evidence: Evidence;
  private readonly ctx: ExtensionContext;
  private readonly onQuit: OnQuit;

  constructor(
    pi: Api,
    client: Client,
    pane: string,
    evidence: Evidence,
    ctx: ExtensionContext,
    onQuit: OnQuit = () => undefined,
  ) {
    this.pi = pi;
    this.client = client;
    this.evidence = evidence;
    this.ctx = ctx;
    this.onQuit = onQuit;
    this.path = `/api/agents/${encodeURIComponent(pane)}/settings`;
  }

  stop(): void {
    this.controller.abort();
  }

  private current(): Settings {
    const model = this.ctx.model;
    return {
      model: model ? { provider: model.provider, id: model.id } : null,
      thinking: this.pi.getThinkingLevel(),
      models: modelChoices(this.ctx),
      commands: commands(this.pi),
    };
  }

  /** Hook publications stay ordered; failures are retried by the subscription loop. */
  publish(): Promise<void> {
    this.publication = this.publication
      .catch(() => undefined)
      .then(async () => {
        if (this.controller.signal.aborted) return;
        await this.client.json(
          "PUT",
          this.path,
          { evidence: this.evidence, settings: this.current() },
          this.controller.signal,
        );
      });
    return this.publication;
  }

  start(): void {
    if (this.watching) return;
    this.watching = true;
    void this.stream();
  }

  private async stream(): Promise<void> {
    const signal = this.controller.signal;
    let delay = 250;
    const query = new URLSearchParams({ ...this.evidence });
    while (!signal.aborted) {
      try {
        await this.publish();
        const events = await this.client.events(`${this.path}/requests?${query}`, signal);
        for await (const event of events) {
          if (signal.aborted) break;
          if (event.event === "quit") await this.quit(JSON.parse(event.data));
          else if (event.event === "settings") await this.apply(JSON.parse(event.data));
          else continue;
          delay = 250;
        }
      } catch {
        // The portal may be absent at startup. A settings hook never fails the session.
      }
      if (!signal.aborted) await sleep(delay, signal);
      delay = Math.min(delay * 2, 10_000);
    }
  }

  /**
   * Serve asks this session to quit so that it restarts on the same session file. Pi agrees by
   * answering with its settings, then quits when its current turn ends. Serve starts it again
   * once the shell is back. An extension without this handler never answers, so serve knows
   * that Pi will not quit. A repeated request is answered again.
   */
  async quit(value: unknown): Promise<void> {
    if (
      this.controller.signal.aborted ||
      !request(value) ||
      value.change !== undefined ||
      value.evidence.session_file !== this.evidence.session_file ||
      value.evidence.session_id !== this.evidence.session_id
    )
      return;
    await this.publication.catch(() => undefined);
    if (this.controller.signal.aborted) return;
    await this.client.json(
      "POST",
      `${this.path}/requests/${encodeURIComponent(value.id)}/result`,
      { evidence: this.evidence, settings: this.current() },
      this.controller.signal,
    );
    if (this.quitting) return;
    this.quitting = true;
    this.onQuit();
    this.ctx.shutdown();
  }

  async apply(value: unknown): Promise<void> {
    if (
      this.controller.signal.aborted ||
      !request(value) ||
      value.evidence.session_file !== this.evidence.session_file ||
      value.evidence.session_id !== this.evidence.session_id
    )
      return;
    let error: string | undefined;
    try {
      if (value.change?.model) {
        const { provider, id } = value.change.model;
        const model = this.ctx.modelRegistry.find(provider, id);
        if (!model) throw new Error("unknown model");
        if (!(await this.pi.setModel(model))) throw new Error(`no credentials for ${provider}`);
      }
      if (this.controller.signal.aborted) return;
      if (value.change?.thinking) this.pi.setThinkingLevel(value.change.thinking);
    } catch (failure) {
      error = failure instanceof Error ? failure.message : String(failure);
    }
    await this.publication.catch(() => undefined);
    if (this.controller.signal.aborted) return;
    await this.client.json(
      "POST",
      `${this.path}/requests/${encodeURIComponent(value.id)}/result`,
      {
        evidence: this.evidence,
        ...(error ? { error } : { settings: this.current() }),
      },
      this.controller.signal,
    );
  }
}

export function registerSettings(
  pi: ExtensionAPI,
  client: Client,
  pane: string | undefined,
  onQuit: OnQuit = () => undefined,
): void {
  const catalogueFlag = "dogsled-model-catalogue";
  pi.registerFlag(catalogueFlag, {
    type: "boolean",
    description: "Publish model choices for Dogsled catalogue discovery",
  });
  let session: SessionSettings | undefined;
  pi.on("session_start", (_event, ctx) => {
    session?.stop();
    session = undefined;
    if (pi.getFlag(catalogueFlag) === true) {
      pi.appendEntry("dogsled.model-catalogue.v1", modelChoices(ctx));
      return;
    }
    if (!pane || !text(pane, 128)) return;
    try {
      const session_file = ctx.sessionManager.getSessionFile(),
        session_id = ctx.sessionManager.getSessionId();
      if (!text(session_file, 4096) || !text(session_id, 1024)) return;
      session = new SessionSettings(pi, client, pane, { session_file, session_id }, ctx, onQuit);
      session.start();
    } catch {
      /* Missing session evidence leaves settings unavailable. */
    }
  });
  pi.on("model_select", () => {
    void session?.publish().catch(() => undefined);
  });
  pi.on("thinking_level_select", () => {
    void session?.publish().catch(() => undefined);
  });
  pi.on("session_shutdown", () => {
    session?.stop();
    session = undefined;
  });
}
