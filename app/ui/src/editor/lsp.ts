/**
 * Tier 1 code intelligence (northstar §10): the daemon starts the language
 * server on demand under the supervisor (memory cap, idle stop). The UI opens a
 * file with `lsp.open`, sends the full text after edits with `lsp.change`
 * (debounced), and asks for diagnostics and hover. If the server is missing,
 * the person is asked before it is downloaded.
 */
import { createSignal } from "solid-js";
import { ws } from "../core/layout";
import { notify } from "../core/notify";
import { call, subscribe } from "../core/rpc";
import type { Issue, TextEdit } from "./doc";

/** off: no Java file opened yet; stopped: stopped by the person (or idle). */
export type LspState =
  "off" | "starting" | "libraries" | "ready" | "stopped" | "missing" | "installing" | "error";
export const [lspState, setLspState] = createSignal<LspState>("off");
/** Why the server last stopped when the daemon stopped it (idle, cap, exited). */
export const [stopReason, setStopReason] = createSignal<string | null>(null);

const REASON: Record<string, string> = {
  idle: "stopped (idle)",
  cap: "stopped (limit)",
  exited: "stopped (exited)",
};
/** The server runs but has not yet looked at the text as it is now. */
export const [checking, setChecking] = createSignal(false);
/** The status line's word for the server's state. */
export const lspLabel = () =>
  lspState() === "ready" && checking()
    ? "checking"
    : lspState() === "stopped"
      ? (REASON[stopReason() ?? ""] ?? "stopped")
      : LSP_LABEL[lspState()];

let watching = false;
/** The daemon stops idle servers on its own; the status line follows. */
function watchStops() {
  if (watching) return;
  watching = true;
  void subscribe(["lsp.stopped", "lsp.preparing", "lsp.build_changed"], (e) => {
    if (e.topic === "lsp.preparing" && lspState() === "starting") setLspState("libraries");
    if (e.topic === "lsp.build_changed") askReload();
    if (e.topic !== "lsp.stopped") return;
    const p = e.payload as { data?: { reason?: string }; reason?: string } | undefined;
    const reason = p?.data?.reason ?? p?.reason;
    if (!reason || reason === "request") return;
    for (const f of live) f.detach();
    setStopReason(reason);
    setLspState("stopped");
  }).catch(() => {
    watching = false;
  });
}

let asking = false;
/** `pom.xml` or a Gradle file changed: its libraries are loaded when the person says so. */
function askReload() {
  if (asking) return;
  asking = true;
  notify({
    kind: "info",
    text: "The build files changed. Reload to use the new libraries and modules.",
    actions: [{ label: "Reload", run: () => void restartAll() }],
  });
  setTimeout(() => {
    asking = false;
  }, 10_000);
}

const told = new Set<string>();
/** The last opened repository's libraries are unknown: names from them are unresolved, not wrong. */
export const [noLibraries, setNoLibraries] = createSignal(false);
/** Once per server: its libraries could not be resolved, so imports will show as errors. */
function tellLibraries(service?: string, error?: string, untrusted?: boolean) {
  setNoLibraries(Boolean(error));
  // The trust question is already on screen.
  if (!service || !error || untrusted || told.has(service)) return;
  told.add(service);
  notify({
    kind: "error",
    text: `The libraries of this repository could not be resolved (${error}). Imports from them show as errors until the build works.`,
  });
}

interface LspDiagnostic {
  range: { start: { line: number; character: number }; end: { line: number; character: number } };
  severity?: number;
  message: string;
}

const NOT_INSTALLED = /not installed/i;
/** Parameter hints as `lsp.signature_help` returns them (spans are UTF-16 offsets into the label). */
export interface SignatureHelp {
  signatures: {
    label: string;
    documentation?: string | null;
    parameters: { label?: string | null; span?: [number, number] | null }[];
    active_parameter?: number | null;
  }[];
  active_signature: number;
  active_parameter?: number | null;
}

export interface CompletionItem {
  /** Position in the latest list, for `resolveCompletion`. */
  index?: number;
  label: string;
  kind?: number;
  detail?: string;
  insert?: string;
  sort?: string;
}

export type LocateKind = "definition" | "implementation" | "type_definition" | "references";
export interface Location {
  uri: string;
  path: string | null;
  range: { start: { line: number; character: number }; end: { line: number; character: number } };
}

let asked = false;
const live = new Set<LspFile>();
const busy = new Set<LspFile>();

let following = false;
/**
 * One question for all open files, answered when the server says something new
 * about any of them: a class they use changed, or was made, moved or deleted.
 */
async function follow() {
  if (following) return;
  following = true;
  let since = 0;
  try {
    for (;;) {
      const files = [...live].filter((f) => f.ready);
      if (!files.length) return;
      // Short enough that a file opened meanwhile is soon asked about too.
      const r = await call<{
        seq: number;
        files: { path: string; diagnostics: LspDiagnostic[]; current: boolean }[];
        reopen: string[];
      }>("lsp.watch", { paths: files.map((f) => f.path), since, wait_ms: 5000 }, 30_000);
      since = r.seq;
      for (const f of files) {
        const said = r.files.find((x) => x.path === f.path);
        if (said) f.told(said.diagnostics, said.current);
        if (r.reopen.includes(f.path)) f.again();
      }
      // A file being opened again is not there at once.
      if (r.reopen.length) await new Promise((done) => setTimeout(done, 500));
    }
  } catch {
    // The connection went: the next file opened, or typed in, starts it again.
  } finally {
    following = false;
  }
}
let installing: Promise<void> | null = null;

function askInstall(retry: () => void) {
  if (asked) return;
  asked = true;
  setLspState("missing");
  notify({
    kind: "error",
    text: "Java code intelligence needs Eclipse JDT LS (about 50 MB, downloaded from eclipse.org and checked by hash).",
    actions: [{ label: "Install", run: () => void install().then(retry) }],
  });
}

export function install(): Promise<void> {
  if (installing) return installing;
  setLspState("installing");
  // Downloads and unpacks about 50 MB: allow up to ten minutes.
  installing = call("lsp.install", { language: "java" }, 600_000)
    .then(() => {
      notify({ kind: "success", text: "Eclipse JDT LS installed." });
      setLspState("starting");
    })
    .catch((e: Error) => {
      setLspState("error");
      notify({ kind: "error", text: `Could not install JDT LS: ${e.message}` });
    })
    .finally(() => {
      installing = null;
      asked = false;
    });
  return installing;
}

const toIssue = (d: LspDiagnostic): Issue => ({
  range: {
    start: { line: d.range.start.line, col: d.range.start.character },
    end: { line: d.range.end.line, col: d.range.end.character },
  },
  message: d.message,
  source: "Java",
  severity:
    d.severity === 2
      ? "warning"
      : d.severity && d.severity > 2
        ? "info"
        : noLibraries() &&
            /cannot be resolved|is undefined for the type|is not a member of/.test(d.message)
          ? "unresolved"
          : "error",
});

/** One file's session with the language server. */
export class LspFile {
  private timer: ReturnType<typeof setTimeout> | undefined;
  private open = false;
  private disposed = false;
  private pulls = 0;
  private starting = false;

  constructor(
    readonly path: string,
    private readonly onDiagnostics: (issues: Issue[], current: boolean) => void,
    readonly text: () => string,
  ) {
    live.add(this);
    watchStops();
  }

  /** The server was stopped: forget the open state and clear its diagnostics. */
  detach() {
    this.open = false;
    this.pulls++;
    this.setBusy(false);
    this.onDiagnostics([], false);
  }

  /** Open the file in the server (starts it on demand). */
  async start(text: string) {
    this.starting = true;
    try {
      if (lspState() !== "ready") setLspState("starting");
      // The first start in a repository may resolve its libraries with Maven or Gradle.
      const r = await call<{
        server?: { service?: string; detail?: { classpath_error?: string; untrusted?: boolean } };
      }>("lsp.open", { path: this.path, text }, 600_000);
      this.starting = false;
      if (this.disposed) {
        // Its tab was closed meanwhile.
        void call("lsp.close", { path: this.path }).catch(() => {});
        return;
      }
      this.open = true;
      const detail = r.server?.detail;
      tellLibraries(r.server?.service, detail?.classpath_error, detail?.untrusted);
      setStopReason(null);
      setLspState("ready");
      // What was typed while it started.
      if (this.text() !== text) await this.send();
      else void this.pull();
      follow();
    } catch (e) {
      this.starting = false;
      const m = e instanceof Error ? e.message : String(e);
      if (NOT_INSTALLED.test(m)) askInstall(() => void this.start(this.text()));
      else setLspState("error");
    }
  }

  /** Full text after edits, debounced; then fresh diagnostics. */
  changed() {
    if (!this.open) {
      // Stopped by the daemon (idle): typing starts it again, quietly.
      if (!this.starting && lspState() === "stopped" && stopReason()) void this.start(this.text());
      return;
    }
    clearTimeout(this.timer);
    this.timer = setTimeout(() => {
      this.timer = undefined;
      void this.send();
    }, 350);
  }

  private async send() {
    try {
      await call("lsp.change", { path: this.path, text: this.text() });
      void this.pull();
    } catch {
      // The next edit, or the watch, sends the whole text again.
    }
  }

  /** The server lost the file (deleted and back, moved): it gets the text again. */
  again() {
    if (this.open && !this.timer) void this.send();
  }

  /** What the server said by itself, as another file changed what this one uses. */
  told(list: LspDiagnostic[], current: boolean) {
    // Not about the text here when some of it is still to be sent.
    if (!this.open || this.disposed || this.timer || !current) return;
    this.onDiagnostics(list.map(toIssue), true);
  }

  /** Asks until the server has looked at this text: in a large repository that may take minutes. */
  private async pull() {
    const mine = ++this.pulls;
    const slow = setTimeout(() => this.setBusy(true), 1500);
    try {
      while (!this.disposed && this.open && mine === this.pulls) {
        const r = await call<{ diagnostics: LspDiagnostic[]; current?: boolean }>(
          "lsp.diagnostics",
          { path: this.path, wait_ms: 8000 },
          30_000,
        );
        if (this.disposed || !this.open || mine !== this.pulls) return;
        const current = r.current !== false;
        if (current || r.diagnostics?.length)
          this.onDiagnostics((r.diagnostics ?? []).map(toIssue), current);
        if (current) return;
        // A server that is going away answers at once.
        await new Promise((done) => setTimeout(done, 200));
      }
    } catch {
      // The watch brings them when the server answers again.
    } finally {
      clearTimeout(slow);
      if (mine === this.pulls) this.setBusy(false);
    }
  }

  private setBusy(on: boolean) {
    if (on) busy.add(this);
    else busy.delete(this);
    setChecking(busy.size > 0);
  }

  /** Whether an absolute path (the server resolves links, so `/private/var` for `/var`) is this file. */
  owns(path: string) {
    return path === this.path || path.endsWith(this.path) || this.path.endsWith(path);
  }

  get ready() {
    return this.open;
  }

  /** Send the current text now (completion must see what was just typed). */
  async flush() {
    if (!this.open) return;
    clearTimeout(this.timer);
    this.timer = undefined;
    try {
      await call("lsp.change", { path: this.path, text: this.text() });
      void this.pull();
    } catch {
      // The next edit resends the text.
    }
  }

  async complete(line: number, character: number): Promise<CompletionItem[]> {
    if (!this.open) return [];
    try {
      await this.flush();
      const r = await call<{ items?: CompletionItem[] }>("lsp.completion", {
        path: this.path,
        line,
        character,
        limit: 200,
      });
      return r.items ?? [];
    } catch {
      return [];
    }
  }

  /** Edits a picked completion also needs, such as its import (`doc.edit` shape). */
  async resolveCompletion(index: number): Promise<TextEdit[]> {
    if (!this.open) return [];
    try {
      const r = await call<{ edits?: TextEdit[] }>("lsp.completion_resolve", {
        path: this.path,
        index,
      });
      return r.edits ?? [];
    } catch {
      return [];
    }
  }

  /** Definition, implementation, type definition or references at a position. */
  async locate(
    kind: LocateKind,
    line: number,
    character: number,
    /** For usages: those of the workspace's other repositories instead of this one's. */
    others = false,
  ): Promise<Location[]> {
    if (!this.open) return [];
    try {
      // Usages also look in the workspace's other repositories (the daemon confirms each).
      const workspace = others ? ws()?.root : undefined;
      if (others && !workspace) return [];
      const r = await call<{ locations?: Location[] }>(
        `lsp.${kind}`,
        {
          path: this.path,
          line,
          character,
          ...(kind === "references" ? { declaration: false } : {}),
          ...(workspace ? { workspace, others_only: true } : {}),
        },
        kind === "references" ? 120_000 : undefined,
      );
      return r.locations ?? [];
    } catch {
      return [];
    }
  }

  async hover(line: number, character: number): Promise<string | null> {
    if (!this.open) return null;
    try {
      const r = await call<{ text?: string }>("lsp.hover", { path: this.path, line, character });
      return r.text?.trim() || null;
    } catch {
      return null;
    }
  }

  /** Parameter hints for the call around a position; null when not in a call. */
  async signature(line: number, character: number): Promise<SignatureHelp | null> {
    if (!this.open) return null;
    try {
      await this.flush();
      const r = await call<SignatureHelp>("lsp.signature_help", {
        path: this.path,
        line,
        character,
      });
      return r.signatures?.length ? r : null;
    } catch {
      return null;
    }
  }

  dispose() {
    live.delete(this);
    this.disposed = true;
    this.setBusy(false);
    clearTimeout(this.timer);
    if (this.open) void call("lsp.close", { path: this.path }).catch(() => {});
  }
}

/** Start (or restart after a stop) the server for every open Java file. */
export async function startAll() {
  for (const f of live) await f.start(f.text());
  if (!live.size) notify({ kind: "info", text: "Open a Java file to start its language server." });
}

/** Stop every running server; its memory is released at once. */
export async function stopAll() {
  try {
    await call("lsp.stop", {});
  } catch {
    // Already stopped.
  }
  for (const f of live) f.detach();
  setLspState("stopped");
}

export async function restartAll() {
  await stopAll();
  await startAll();
}

export const LSP_LABEL: Record<LspState, string> = {
  off: "not loaded",
  starting: "starting",
  libraries: "resolving libraries",
  ready: "ready",
  stopped: "stopped",
  missing: "not installed",
  installing: "installing",
  error: "failed",
};
