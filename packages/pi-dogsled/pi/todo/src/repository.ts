/**
 * Canonical origin identity, independent of clone transport and checkout path.
 * @param {string} origin Git's origin URL.
 * @returns {string | undefined} Canonical host/path, or undefined for a non-repository origin.
 */
const checkoutIdentity = (origin: string): string | undefined => {
    const value = origin.trim(),
      scp = value.includes("://")
        ? null
        : /^(?:[^/@:\s]+@)?(?<host>[^/:\s]+):(?<path>[^\s]+)$/u.exec(value),
      url = URL.parse(
        scp?.groups === undefined ? value : `ssh://${scp.groups["host"]}/${scp.groups["path"]}`,
      );
    if (url === null) {
      return undefined;
    }
    const path = url.pathname
      .replace(/^\//u, "")
      .replace(/\/$/u, "")
      .replace(/\.git$/u, "");
    if (
      !["ssh:", "https:", "http:", "git:"].includes(url.protocol) ||
      url.hostname === "" ||
      url.search !== "" ||
      url.hash !== "" ||
      path === "" ||
      path.split("/").some((part) => part === "" || part === "." || part === "..")
    ) {
      return undefined;
    }
    return `${url.hostname.toLowerCase()}/${path}`;
  },
  /**
   * Requires a supported repository identity for an import.
   * @param {string} origin Git origin URL.
   * @returns {string} Canonical repository identity.
   */
  repositoryIdentity = (origin: string): string => {
    const identity = checkoutIdentity(origin);
    if (identity === undefined) {
      throw new Error("IMPORT_FAILED: origin must identify a remote repository host/path");
    }
    return identity;
  };

export { checkoutIdentity, repositoryIdentity };
