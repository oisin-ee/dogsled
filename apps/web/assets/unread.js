// The browser side of read receipts: storage, focus and visibility only. The core decides
// which reply is unread; the shell reads the stored keys here and stores the keys that the
// core accepted.
(() => {
  const changed = "dogsled:reply-seen";
  const edge = "dogsled:read-edge";
  const prefix = "dogsled:seen-reply:";
  // With storage disabled, receipts last for this open portal.
  const memory = new Set();
  const announce = () => window.dispatchEvent(new Event(changed));
  window.dogsledReceipts = {
    keys() {
      const keys = new Set(memory);
      try {
        for (let index = 0; index < localStorage.length; index += 1) {
          const key = localStorage.key(index);
          if (key?.startsWith(prefix)) keys.add(key);
        }
      } catch { /* Storage is disabled. */ }
      return [...keys];
    },
    store(key) {
      if (!key?.startsWith(prefix) || memory.has(key)) return;
      memory.add(key);
      try { localStorage.setItem(key, "1"); }
      catch { /* Storage is disabled. */ }
      announce();
    },
  };
  // Another tab stored or cleared a receipt.
  window.addEventListener("storage", event => {
    if (event.key === null || event.key.startsWith(prefix)) announce();
  });
  // Report the reply of a read edge each time it intersects in a focused, visible page.
  class ReadEdge extends HTMLElement {
    // Always get a fresh intersection after refocus: a hidden tab may have changed scroll position.
    observe = () => {
      this.observer?.disconnect();
      this.observer = undefined;
      if (document.visibilityState !== "visible" || !document.hasFocus() || !this.isConnected) return;
      const observer = new IntersectionObserver(entries => {
        if (this.observer !== observer || !this.isConnected || !entries.at(-1)?.isIntersecting ||
            document.visibilityState !== "visible" || !document.hasFocus()) return;
        const { host, pane, session, id } = this.dataset;
        if (host && pane && session && id) {
          window.dispatchEvent(new CustomEvent(edge, { detail: { host, pane, session, id } }));
        }
        observer.disconnect();
      });
      this.observer = observer;
      observer.observe(this);
    };
    connectedCallback() {
      window.addEventListener("focus", this.observe);
      document.addEventListener("visibilitychange", this.observe);
      this.observe();
    }
    disconnectedCallback() {
      window.removeEventListener("focus", this.observe);
      document.removeEventListener("visibilitychange", this.observe);
      this.observer?.disconnect();
      this.observer = undefined;
    }
  }
  customElements.define("dogsled-read-edge", ReadEdge);
  // The shell may have asked before this script ran.
  announce();
})();
