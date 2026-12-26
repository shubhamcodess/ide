/**
 * Errors of the window itself. A part that failed while it was drawn no longer
 * follows what happens, and looks as if nothing was wrong: so it is said, with
 * the way out and the words that help to repair it (ADR-0097).
 */
import { notify } from "./notify";
import { copyToClipboard } from "./os";
import { RpcError } from "./rpc";

/** Harmless, or told elsewhere. */
const QUIET = /ResizeObserver loop|^Script error\.?$|AbortError|Canceled/i;
const told = new Set<string>();

export function wordsOf(e: unknown): string | null {
  // An answer of the daemon is told where it was asked for.
  if (e instanceof RpcError) return null;
  const text = e instanceof Error ? `${e.name}: ${e.message}` : String(e ?? "");
  return !text || QUIET.test(text) ? null : text;
}
function tell(e: unknown) {
  const text = wordsOf(e);
  if (!text || told.has(text)) return;
  told.add(text);
  const all = e instanceof Error && e.stack ? `${text}\n${e.stack}` : text;
  notify({
    kind: "error",
    text: `A part of the window stopped: ${text.slice(0, 160)}. Files are safe with the program behind it; load the window again.`,
    actions: [
      { label: "Load again", run: () => location.reload() },
      { label: "Copy the details", run: () => void copyToClipboard(all) },
    ],
  });
}
export function hearErrors() {
  window.addEventListener("error", (e) => tell(e.error ?? e.message));
  window.addEventListener("unhandledrejection", (e) => tell(e.reason));
}
