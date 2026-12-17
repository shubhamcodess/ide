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
export interface Snapshot {
  id: number;
  root: string;
  path: string;
  version: number;
  language: string | null;
  tokens: number[];
}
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
    return new DocSession(snap, file.text);
  }

  get version() {
    return this.snap.version;
  }

  /** Sends edits in order. `current` gives the editor's full text for a resync. */
  edit(edits: TextEdit[], current: () => string): Promise<void> {
    const run = async () => {
      try {
        const r = await call<{ version: number }>("doc.edit", {
          id: this.snap.id,
          version: this.snap.version,
          edits,
        });
        this.snap.version = r.version;
      } catch {
        await this.resync(current());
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

  async save(): Promise<void> {
    await this.queue;
    await call("doc.save", { id: this.snap.id });
  }

  close(): void {
    const id = this.snap.id;
    if (release(id)) void this.queue.then(() => call("doc.close", { id }).catch(() => {}));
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
