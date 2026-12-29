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
import { call, settingOf, subscribe } from "../core/rpc";
import type { Issue, TextEdit } from "./doc";

/** The languages with a server, and what is said about each. */
export type Lang = "java" | "kotlin";
export const SERVERS: Record<Lang, { name: string; server: string; size: string; from: string }> = {
  java: { name: "Java", server: "Eclipse JDT LS", size: "50 MB", from: "eclipse.org" },
  kotlin: {
    name: "Kotlin",
    server: "JetBrains' Kotlin server (alpha)",
    size: "370 MB, 1.2 GB on disk",
    from: "jetbrains.com",
  },
};
export const LANGS = Object.keys(SERVERS) as Lang[];
/** The language whose server looks after a file. Build scripts (`.kts`) are not part of the code. */
export const langOf = (path: string): Lang | null =>
  /\.java$/i.test(path) ? "java" : /\.kt$/i.test(path) ? "kotlin" : null;

/** One value for each language. */
function perLang<T>(first: T) {
  const all = Object.fromEntries(LANGS.map((l) => [l, createSignal<T>(first)])) as Record<
    Lang,
    ReturnType<typeof createSignal<T>>
  >;
  return [
    (lang: Lang = "java") => all[lang][0](),
    (lang: Lang, value: T) => void all[lang][1](() => value),
  ] as const;
}

/** off: no file of the language opened yet; stopped: stopped by the person (or idle). */
export type LspState =
  "off" | "starting" | "libraries" | "ready" | "stopped" | "missing" | "installing" | "error";
export const [lspState, setLspState] = perLang<LspState>("off");
/** Why the server last stopped when the daemon stopped it (idle, cap, exited). */
export const [stopReason, setStopReason] = perLang<string | null>(null);

const REASON: Record<string, string> = {
  idle: "stopped (idle)",
  cap: "stopped (limit)",
  exited: "stopped (exited)",
};
/** The server runs but has not yet looked at the text as it is now. */
export const [checking, setChecking] = perLang(false);
/** The status line's word for the server's state. */
export const lspLabel = (lang: Lang = "java") =>
  lspState(lang) === "ready" && checking(lang)
    ? "checking"
    : lspState(lang) === "stopped"
      ? (REASON[stopReason(lang) ?? ""] ?? "stopped")
      : LSP_LABEL[lspState(lang)];

interface Unseen {
  root?: string;
  unseen?: boolean;
  no_compiler?: boolean;
}
interface Stopped {
  reason?: string;
  language?: Lang;
}
/** Java works without the latest Kotlin of its repository, and why. */
export const [kotlinUnseen, setKotlinUnseen] = createSignal<string | null>(null);
const NO_COMPILER =
  "Java cannot see the Kotlin of this repository: its Kotlin compiler is not on this computer. Build the project once.";

let watching = false;
/** The daemon stops idle servers on its own; the status line follows. */
function watchStops() {
  if (watching) return;
  watching = true;
  // Chosen here or by an agent: only a new start takes another JDK.
  void subscribe(["settings.changed"], (e) => {
    if (settingOf(e) === "project.jdk") void restartAll().catch(() => undefined);
  }).catch(() => undefined);
  void subscribe(["lsp.stopped", "lsp.preparing", "lsp.kotlin_unseen"], (e) => {
    if (e.topic === "lsp.preparing")
      for (const l of LANGS) if (lspState(l) === "starting") setLspState(l, "libraries");
    if (e.topic === "lsp.kotlin_unseen") {
      const p = e.payload as ({ data?: Unseen } & Unseen) | undefined;
      const { unseen, no_compiler, root = "" } = p?.data ?? p ?? {};
      setKotlinUnseen(
        !unseen
          ? null
          : no_compiler
            ? NO_COMPILER
            : "Some Kotlin does not compile, so Java sees its last good state.",
      );
      if (no_compiler && !told.has(root)) {
        told.add(root);
        notify({ kind: "error", text: NO_COMPILER });
      }
      return;
    }
    if (e.topic !== "lsp.stopped") return;
    const p = e.payload as ({ data?: Stopped } & Stopped) | undefined;
    const reason = p?.data?.reason ?? p?.reason;
    const lang = p?.data?.language ?? p?.language ?? "java";
    if (!reason || reason === "request") return;
    for (const f of live) if (f.lang === lang) f.detach();
    setStopReason(lang, reason);
    setLspState(lang, "stopped");
  }).catch(() => {
    watching = false;
  });
}

const told = new Set<string>();
/** The last opened repository's libraries are unknown: names from them are unresolved, not wrong. */
export const [noLibraries, setNoLibraries] = perLang(false);
/** Once per server: its libraries could not be resolved, so imports will show as errors. */
function tellLibraries(lang: Lang, service?: string, error?: string, untrusted?: boolean) {
  setNoLibraries(lang, Boolean(error));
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
  /** Beside the label: what it takes, and what it gives. */
  signature?: string | null;
  result?: string | null;
  /** The server writes the text itself (`resolveCompletion`), brackets and import included. */
  by_server?: boolean;
}

export type LocateKind = "definition" | "implementation" | "type_definition" | "references";
export interface Location {
  uri: string;
  path: string | null;
  range: { start: { line: number; character: number }; end: { line: number; character: number } };
}

const asked = new Set<Lang>();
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
const installing = new Map<Lang, Promise<void>>();

function askInstall(lang: Lang, retry: () => void) {
  if (asked.has(lang)) return;
  asked.add(lang);
  setLspState(lang, "missing");
  const s = SERVERS[lang];
  notify({
    kind: "error",
    text: `${s.name} code intelligence needs ${s.server} (about ${s.size}, downloaded from ${s.from} and checked by hash).`,
    actions: [{ label: "Install", run: () => void install(lang).then(retry) }],
  });
}

export function install(lang: Lang = "java"): Promise<void> {
  const now = installing.get(lang);
  if (now) return now;
  setLspState(lang, "installing");
  const { server } = SERVERS[lang];
  // Hundreds of megabytes over a slow line take long.
  const made = call("lsp.install", { language: lang }, 3_600_000)
    .then(() => {
      notify({ kind: "success", text: `${server} installed.` });
      setLspState(lang, "starting");
    })
    .catch((e: Error) => {
      setLspState(lang, "error");
      notify({ kind: "error", text: `Could not install ${server}: ${e.message}` });
    })
    .finally(() => {
      installing.delete(lang);
      asked.delete(lang);
    });
  installing.set(lang, made);
  return made;
}

const toIssue = (lang: Lang, d: LspDiagnostic): Issue => ({
  range: {
    start: { line: d.range.start.line, col: d.range.start.character },
    end: { line: d.range.end.line, col: d.range.end.character },
  },
  message: d.message,
  source: SERVERS[lang].name,
  severity:
    d.severity === 2
      ? "warning"
      : d.severity && d.severity > 2
        ? "info"
        : noLibraries(lang) &&
            /cannot be resolved|is undefined for the type|is not a member of|^Unresolved reference/.test(
              d.message,
            )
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
  readonly lang: Lang;

  constructor(
    readonly path: string,
    private readonly onDiagnostics: (issues: Issue[], current: boolean) => void,
    readonly text: () => string,
  ) {
    this.lang = langOf(path) ?? "java";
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
      if (lspState(this.lang) !== "ready") setLspState(this.lang, "starting");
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
      tellLibraries(this.lang, r.server?.service, detail?.classpath_error, detail?.untrusted);
      setStopReason(this.lang, null);
      setLspState(this.lang, "ready");
      // What was typed while it started.
      if (this.text() !== text) await this.send();
      else void this.pull();
      follow();
    } catch (e) {
      this.starting = false;
      const m = e instanceof Error ? e.message : String(e);
      if (NOT_INSTALLED.test(m)) askInstall(this.lang, () => void this.start(this.text()));
      else setLspState(this.lang, "error");
    }
  }

  /** Full text after edits, debounced; then fresh diagnostics. */
  changed() {
    if (!this.open) {
      // Stopped by the daemon (idle): typing starts it again, quietly.
      if (!this.starting && lspState(this.lang) === "stopped" && stopReason(this.lang))
        void this.start(this.text());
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
    this.onDiagnostics(
      list.map((d) => toIssue(this.lang, d)),
      true,
    );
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
          this.onDiagnostics(
            (r.diagnostics ?? []).map((d) => toIssue(this.lang, d)),
            current,
          );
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
    setChecking(
      this.lang,
      [...busy].some((f) => f.lang === this.lang),
    );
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

  /**
   * Edits a picked completion also needs, such as its import (`doc.edit`
   * shape); all of it when the server writes the text, with where the cursor goes.
   */
  async resolveCompletion(
    index: number,
  ): Promise<{ edits: TextEdit[]; cursor?: { line: number; col: number } | null }> {
    if (!this.open) return { edits: [] };
    try {
      const r = await call<{
        edits?: TextEdit[];
        cursor?: { line: number; col: number } | null;
      }>("lsp.completion_resolve", { path: this.path, index });
      return { edits: r.edits ?? [], cursor: r.cursor };
    } catch {
      return { edits: [] };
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

/** Start (or restart after a stop) the server for every open file of a language, or of all. */
export async function startAll(lang?: Lang) {
  const files = [...live].filter((f) => !lang || f.lang === lang);
  for (const f of files) await f.start(f.text());
  if (!files.length)
    notify({
      kind: "info",
      text: `Open a ${lang ? SERVERS[lang].name : "Java or Kotlin"} file to start its language server.`,
    });
}

/** Stop the running servers of a language, or all; their memory is released at once. */
export async function stopAll(lang?: Lang) {
  const used = LANGS.filter((l) => (lang ? l === lang : lspState(l) !== "off"));
  try {
    await call("lsp.stop", lang ? { language: lang } : {});
  } catch {
    // Already stopped.
  }
  for (const f of live) if (!lang || f.lang === lang) f.detach();
  for (const l of used) setLspState(l, "stopped");
}

export async function restartAll(lang?: Lang) {
  await stopAll(lang);
  await startAll(lang);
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
