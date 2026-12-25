/** Addresses of databases: from host, port and name to `jdbc:…` and back. */

export interface Kind {
  id: string;
  name: string;
  /** Without one the database is a file. */
  port?: number;
  /** What stands before the host or the file. */
  lead: string;
  /** What the last part is called there. */
  base?: string;
}
/** In the order most people look for them; the drivers are found by the daemon. */
export const KINDS: Kind[] = [
  { id: "postgresql", name: "PostgreSQL", port: 5432, lead: "jdbc:postgresql://" },
  { id: "mysql", name: "MySQL", port: 3306, lead: "jdbc:mysql://" },
  { id: "mariadb", name: "MariaDB", port: 3306, lead: "jdbc:mariadb://" },
  {
    id: "oracle",
    name: "Oracle",
    port: 1521,
    lead: "jdbc:oracle:thin:@//",
    base: "Service name",
  },
  { id: "sqlserver", name: "SQL Server", port: 1433, lead: "jdbc:sqlserver://" },
  { id: "db2", name: "Db2", port: 50000, lead: "jdbc:db2://" },
  { id: "sqlite", name: "SQLite", lead: "jdbc:sqlite:" },
  { id: "h2", name: "H2 file", lead: "jdbc:h2:file:" },
  { id: "hsqldb", name: "HSQLDB file", lead: "jdbc:hsqldb:file:" },
  { id: "derby", name: "Derby", port: 1527, lead: "jdbc:derby://" },
];
export const kindOf = (id: string) => KINDS.find((k) => k.id === id);

export interface Parts {
  /** Empty for a database that is not in the list. */
  kind: string;
  host: string;
  port: string;
  /** Name of the database, or the file. */
  base: string;
  /** Settings behind it, kept as they are. */
  rest: string;
}

const NAME = /(^|;)(databaseName|database)=([^;]*)/i;

/** Null when the address has more to it than the fields can say. */
export function taken(url: string): Parts | null {
  const at = url.trim();
  const kind = KINDS.find((k) => at.toLowerCase().startsWith(k.lead));
  if (!kind) return null;
  const after = at.slice(kind.lead.length);
  if (!kind.port) {
    const cut = after.search(kind.id === "sqlite" ? /\?/ : /;/);
    const base = cut < 0 ? after : after.slice(0, cut);
    if (kind.id === "sqlite" && /^(:|file:)/.test(base)) return null;
    return { kind: kind.id, host: "", port: "", base, rest: cut < 0 ? "" : after.slice(cut) };
  }
  const m = /^(\[[^\]]*\]|[^:/?;,@\\]*)(?::(\d*))?(?=$|[/?;])/.exec(after);
  if (!m) return null;
  const parts = { kind: kind.id, host: m[1] ?? "", port: m[2] ?? "" };
  let tail = after.slice(m[0].length);
  if (kind.id === "sqlserver") {
    if (tail && !tail.startsWith(";")) return null;
    tail = tail.slice(1);
    const base = NAME.exec(tail)?.[3] ?? "";
    const rest = tail.replace(NAME, "").replace(/^;|;$/g, "");
    return { ...parts, base, rest: rest && `;${rest}` };
  }
  if (tail.startsWith("/")) tail = tail.slice(1);
  const cut = tail.search(kind.id === "db2" ? /[:;?]/ : /[?;]/);
  const base = cut < 0 ? tail : tail.slice(0, cut);
  if (base.includes("/")) return null;
  return { ...parts, base, rest: cut < 0 ? "" : tail.slice(cut) };
}

export function made(p: Parts): string {
  const kind = kindOf(p.kind);
  if (!kind) return "";
  if (!kind.port) return `${kind.lead}${p.base.trim()}${p.rest}`;
  const at = `${kind.lead}${p.host.trim()}${p.port.trim() ? `:${p.port.trim()}` : ""}`;
  const base = p.base.trim();
  return kind.id === "sqlserver"
    ? `${at}${base ? `;databaseName=${base}` : ""}${p.rest}`
    : `${at}/${base}${p.rest}`;
}

/** The same place for another kind of database; its settings mean nothing there. */
export function turned(p: Parts, to: string): Parts {
  const was = kindOf(p.kind);
  const now = kindOf(to);
  const file = !now?.port;
  const same = file === !was?.port;
  return {
    kind: to,
    host: file ? "" : p.host || "localhost",
    port: file
      ? ""
      : was?.port && p.port && p.port !== String(was.port)
        ? p.port
        : String(now?.port ?? ""),
    base: same ? p.base : "",
    rest: "",
  };
}

/** H2 and HSQLDB want the file without what they put behind it. */
export const fileFor = (kind: string, path: string) =>
  kind === "h2"
    ? path.replace(/\.(mv|h2)\.db$/, "")
    : kind === "hsqldb"
      ? path.replace(/\.(script|data|properties|log)$/, "")
      : path;

/** A name for the list when none was given. */
export const nameFrom = (p: Parts): string => {
  const kind = kindOf(p.kind);
  if (!kind) return "";
  if (!kind.port) return p.base.split(/[\\/]/).pop() ?? "";
  if (!p.base) return "";
  const host = p.host.replace(/^\[|\]$/g, "");
  return /^(localhost|127\.0\.0\.1|::1)$/.test(host) || !host
    ? `${p.base} local`
    : `${p.base} on ${host}`;
};
