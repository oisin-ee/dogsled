import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { createBashTool } from "@earendil-works/pi-coding-agent";
import { tmpdir } from "node:os";
import { worker } from "./provider-fixture.ts";

/**
 * Runs Git with argument boundaries and explicit exit failure.
 * @param {string} cwd Temporary owned checkout.
 * @returns {Promise<void>} Command completion.
 */
const repository = async (cwd: string): Promise<void> => {
    await createBashTool(cwd).execute("repository", {
      command: "git init && git remote add origin git@github.com:oisin-ee/oisinpi.git",
    });
  },
  /** @returns {Promise<object>} Owned checkout with an origin and its cleanup, without network I/O. */
  checkoutFixture = async (): Promise<{ cwd: string; close: () => Promise<void> }> => {
    const cwd = await mkdtemp(`${tmpdir()}/todo-checkout-`),
      close = async (): Promise<void> => rm(cwd, { force: true, recursive: true });
    try {
      await repository(cwd);
      return { close, cwd };
    } catch (error: unknown) {
      await close();
      throw error;
    }
  },
  /**
   * Makes an owned repository and a seed from the real provider, without network I/O.
   * @param {string} repositoryId Logical identity authored by the lead.
   * @returns {Promise<object>} Temporary checkout and exact claim.
   */
  importFixture = async (
    repositoryId = "github.com/oisin-ee/oisinpi",
  ): Promise<{
    cwd: string;
    seedPath: string;
    origin: Awaited<ReturnType<typeof worker>>;
    removeSeed: () => Promise<void>;
    close: () => Promise<void>;
  }> => {
    const checkout = await checkoutFixture(),
      { cwd } = checkout,
      seedPath = `${cwd}/seed.json`;
    let claimed: Awaited<ReturnType<typeof worker>> | undefined = undefined;
    try {
      const origin = await worker(repositoryId);
      claimed = origin;
      await writeFile(
        seedPath,
        JSON.stringify({
          binding: origin.claimed.binding,
          execution: origin.claimed.binding.execution,
          exported: origin.claimed.exported,
          version: 1,
        }),
      );
      return {
        close: async (): Promise<void> => {
          origin.test.session.dispose();
          await checkout.close();
        },
        cwd,
        origin,
        removeSeed: async (): Promise<void> => {
          await rm(seedPath);
        },
        seedPath,
      };
    } catch (error: unknown) {
      claimed?.test.session.dispose();
      await checkout.close();
      throw error;
    }
  };

export { checkoutFixture, importFixture };
