/**
 * A document open in the daemon (mod-editor). The daemon holds the
 * authoritative text and reparses it with tree-sitter; the UI sends edits with
 * versions (UTF-16 line/column, ADR-0010) and asks for tokens of the lines in
 * view (D-092). Edits are sent strictly in order; a stale edit resyncs the
 * whole text once.
 */
import { call } from "../core/rpc";

export interface Pos {
  line: number;
  col: number;
}
export interface TextEdit {
  range: { start: Pos; end: Pos };
  text: string;
}
export interface Range {
  start: Pos;
  end: Pos;
}
/** A syntax error the daemon's parser found (core-syntax SyntaxIssue). */
export interface Issue {
  range: Range;
  message: string;
  /** Syntax issues are errors; language-server diagnostics carry their own severity. */
  severity?: "error" | "warning" | "info" | "unresolved";
  /** Where it came from: the syntax check or the language server ("Java"). */
  source?: string;
  /** What puts it right: the text for its range. */
  fix?: {
    title: string;
    insert: string;
    /** Where it goes when that is not its range; `was` stands there until then. */
    at?: { from: number; to: number; was: string };
  };
}
/** One symbol of the file's structure (core-syntax OutlineItem). */
export interface OutlineItem {
  name: string;
  kind: string;
  detail?: string;
  range: Range;
  selection: Range;
  children?: OutlineItem[];
  /** Not in the source: what Lombok generates (ADR-0040). */
  generated?: boolean;
}
/** A foldable range (core-syntax FoldRange). */
export interface Fold {
  start: Pos;
  end: Pos;
  kind: string;
}
/** How a file keeps its characters as bytes. */
export interface Encoding {
  name: string;
  /** It starts with a byte order mark. */
  bom: boolean;
}
export interface Snapshot {
  id: number;
  root: string;
  path: string;
  version: number;
  language: string | null;
  encoding?: Encoding;
  tokens: number[];
  issues: Issue[];
  outline: OutlineItem[];
  folding: Fold[];
  /** The version on disk these texts belong to. */
  disk_version?: string | null;
}
/** As editors keep text: the daemon puts a file's own line ends back when it is saved. */
export const unix = (text: string) => text.replace(/\r\n/g, "\n");

interface FileText {
  text: string | null;
  binary: boolean;
  version: string;
  size: number;
}

/** Token kinds in wire order (core-syntax TokenKind). */
export const TOKEN_KINDS = [
  "keyword",
  "type",
  "fn",
  "property",
  "param",
  "string",
  "escape",
  "number",
  "comment",
  "annot",
  "constant",
  "namespace",
  "label",
] as const;

export interface Token {
  line: number;
  col: number;
  len: number;
  kind: number;
}

/** Decodes `[delta_line, delta_col, len, kind]` quadruples. */
export function decodeTokens(data: number[]): Token[] {
  const out: Token[] = [];
  let line = 0;
  let col = 0;
  for (let i = 0; i + 3 < data.length; i += 4) {
    const dl = data[i] ?? 0;
    const dc = data[i + 1] ?? 0;
    line += dl;
    col = dl === 0 ? col + dc : dc;
    out.push({ line, col, len: data[i + 2] ?? 0, kind: data[i + 3] ?? 0 });
  }
  return out;
}

/** Open sessions per daemon document id: the daemon may hand two views the same id. */
const users = new Map<number, number>();
const hold = (id: number) => users.set(id, (users.get(id) ?? 0) + 1);
/** Returns true when this was the last user of the id. */
const release = (id: number) => {
  const n = (users.get(id) ?? 1) - 1;
  if (n > 0) users.set(id, n);
  else users.delete(id);
  return n <= 0;
};

export class DocSession {
  private queue: Promise<unknown> = Promise.resolve();
  private constructor(
    public snap: Snapshot,
    readonly text: string,
  ) {}

  /** Reads the file and opens it as a document. */
  static async open(root: string, path: string): Promise<DocSession> {
    const file = await call<FileText>("file.read", { root, path });
    if (file.binary) throw new Error(`${path} is a binary file`);
    if (file.text == null) throw new Error(`${path} is too large to open as text`);
    const snap = await call<Snapshot>("doc.open", { root, path, text: file.text });
    hold(snap.id);
    return new DocSession(snap, unix(file.text));
  }

  get version() {
    return this.snap.version;
  }

  /** Sends edits in order. `current` gives the editor's full text for a resync. */
  /** Sends edits in order; resolves with the syntax issues at the new version. */
  edit(edits: TextEdit[], current: () => string): Promise<Issue[]> {
    const run = async (): Promise<Issue[]> => {
      try {
        // doc.edit returns the number of issues; the list is fetched only when there are some.
        const r = await call<{ version: number; issues?: number }>("doc.edit", {
          id: this.snap.id,
          version: this.snap.version,
          edits,
        });
        this.snap.version = r.version;
        if (!r.issues) return [];
        const list = await call<{ issues: Issue[] }>("doc.issues", { id: this.snap.id });
        return list.issues ?? [];
      } catch {
        await this.resync(current());
        return this.snap.issues ?? [];
      }
    };
    const next = this.queue.then(run);
    this.queue = next.catch(() => {});
    return next;
  }

  /** Tokens of lines `first..=last` (0-based) at the latest version. */
  async tokens(first: number, last: number): Promise<{ version: number; tokens: Token[] }> {
    await this.queue;
    const r = await call<{ version: number; tokens: number[] }>("doc.tokens", {
      id: this.snap.id,
      first,
      last,
    });
    return { version: r.version, tokens: decodeTokens(r.tokens) };
  }

  /** Outline or folding at the latest version. */
  async view<K extends "outline" | "folding">(
    what: K,
  ): Promise<K extends "outline" ? OutlineItem[] : Fold[]> {
    await this.queue;
    const r = await call<Record<string, unknown>>(`doc.${what}`, { id: this.snap.id });
    return (r[what] ?? []) as K extends "outline" ? OutlineItem[] : Fold[];
  }

  /** For each range, those a selection grows through, the closest first; empty without a grammar. */
  async around(ranges: Range[]): Promise<Range[][]> {
    await this.queue;
    const r = await call<{ around: Range[][] }>("doc.around", { id: this.snap.id, ranges });
    return r.around;
  }

  async save(): Promise<void> {
    await this.queue;
    const r = await call<{ version?: string }>("doc.save", { id: this.snap.id });
    if (r?.version) this.snap.disk_version = r.version;
  }

  close(): void {
    const id = this.snap.id;
    if (release(id)) void this.queue.then(() => call("doc.close", { id }).catch(() => {}));
  }

  /** Starts over from `text`, the file as it is on disk now (reload). */
  async reopen(text: string): Promise<void> {
    await this.queue;
    await this.resync(text);
  }

  private async resync(text: string) {
    const old = this.snap.id;
    this.snap = await call<Snapshot>("doc.open", {
      root: this.snap.root,
      path: this.snap.path,
      text,
    });
    if (old !== this.snap.id) {
      hold(this.snap.id);
      if (release(old)) void call("doc.close", { id: old }).catch(() => {});
    }
  }
}
