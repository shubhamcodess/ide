/**
 * The SQL that a service sends, read from its own log (ADR-0083): Hibernate and Spring's JDBC
 * write each statement and its values when their loggers are asked to, and the thread says which
 * request it belongs to. Nothing is put into the service for it but log levels.
 */
import { createSignal } from "solid-js";

/** Given to a start: the loggers that say it, one line for a statement. */
export const SQL_PROPS: Record<string, string> = {
  "logging.level.org.hibernate.SQL": "debug",
  "logging.level.org.hibernate.orm.jdbc.bind": "trace",
  // Hibernate 5.
  "logging.level.org.hibernate.type.descriptor.sql": "trace",
  "logging.level.org.springframework.jdbc.core.JdbcTemplate": "debug",
  "logging.level.org.springframework.jdbc.core.StatementCreatorUtils": "trace",
  // Where a request begins and ends.
  "logging.level.org.springframework.web.servlet.DispatcherServlet": "debug",
  "spring.jpa.properties.hibernate.format_sql": "false",
  "spring.jpa.properties.hibernate.highlight_sql": "false",
};

const KEY = "sql.shown";
const [on, setOn] = createSignal<string[]>(
  (() => {
    try {
      return JSON.parse(localStorage.getItem(KEY) ?? "[]") as string[];
    } catch {
      return [];
    }
  })(),
);
/** Whether the starts of a run setting say their SQL; kept on this computer only. */
export const saysSql = (run: string) => on().includes(run);
export function sayAlso(run: string, yes: boolean) {
  const next = yes ? [...new Set([...on(), run])] : on().filter((r) => r !== run);
  setOn(next);
  localStorage.setItem(KEY, JSON.stringify(next));
}

export interface LogLine {
  n: number;
  at_ms?: number | undefined;
  text: string;
  message?: string | undefined;
  logger?: string | undefined;
}
export interface Bound {
  type: string;
  /** Nothing where the log does not have all of it. */
  value: string | null | undefined;
}
export interface Sent {
  /** The line of the log. */
  n: number;
  at: number;
  sql: string;
  values: Bound[];
  /** Times it was sent with other values in one go. */
  sets: number;
}
export interface Request {
  id: number;
  /** `GET /orders`, or the thread that did it by itself. */
  name: string;
  thread: string;
  own: boolean;
  at: number;
  status: string;
  sent: Sent[];
}

/** A thread that works by itself begins something new after a rest. */
const REST_MS = 1000;
const REQUESTS = 200;
const SENT = 2000;
const ESC = String.fromCharCode(27);
const COLOUR = new RegExp(`${ESC}\\[[\\d;]*m`, "g");

/** Thread, logger and message of a line; other lines are nobody's here. */
function parts(l: LogLine): { thread: string; logger: string; message: string } | null {
  const text = l.text.replace(COLOUR, "");
  if (l.logger && l.message !== undefined) {
    const t = /"(?:thread_name|thread|threadName|process\.thread\.name)"\s*:\s*"([^"]*)"/.exec(
      text,
    );
    return { thread: t?.[1] ?? "", logger: l.logger, message: l.message };
  }
  const m =
    /((?:[\w$]+\.)*(?:SQL|bind|BasicBinder|JdbcTemplate|StatementCreatorUtils|DispatcherServlet))\s*(?::|--?)\s(.*)$/s.exec(
      text,
    );
  if (!m) return null;
  const lead = text.slice(0, m.index);
  // `[shop] [nio-8080-exec-1] [trace-span]`: the last one that is no number of a trace.
  const all = [...lead.matchAll(/\[([^\]]*)\]/g)].map((x) => (x[1] ?? "").trim());
  const thread = all.filter((t) => t && !/^[0-9a-f]{16,32}-[0-9a-f]{16}(-\w+)?$/i.test(t)).at(-1);
  return { thread: thread ?? "", logger: m[1] ?? "", message: m[2] ?? "" };
}

/** Takes the lines of a log as they come. */
export class SqlLog {
  readonly requests: Request[] = [];
  private readonly now = new Map<string, Request>();
  private ids = 0;
  private count = 0;

  /** Whether there is something new. */
  feed(lines: LogLine[]): boolean {
    let some = false;
    for (const l of lines) if (this.line(l)) some = true;
    return some;
  }

  private begin(thread: string, name: string, own: boolean, at: number): Request {
    const r = { id: ++this.ids, name, thread, own, at, status: "", sent: [] };
    this.now.set(thread, r);
    this.requests.push(r);
    while (this.requests.length > REQUESTS || (this.count > SENT && this.requests.length > 1))
      this.count -= this.requests.shift()?.sent.length ?? 0;
    return r;
  }

  private line(l: LogLine): boolean {
    const p = parts(l);
    if (!p) return false;
    const { thread, message } = p;
    const at = l.at_ms ?? 0;
    const kind = p.logger.replace(/^.*\./, "");
    if (kind === "DispatcherServlet") {
      const go = /^("?)(GET|POST|PUT|PATCH|DELETE|HEAD|OPTIONS)\s+"?([^",\s]+)/.exec(message);
      if (go) {
        this.begin(thread, `${go[2]} ${go[3]}`, false, at);
        return true;
      }
      const done = /^(?:Completed|Exiting from "\w+" dispatch, status) (\d{3})/.exec(message);
      const r = this.now.get(thread);
      if (!done || !r || r.own) return false;
      r.status = done[1] ?? "";
      this.now.delete(thread);
      return true;
    }
    const open = this.now.get(thread);
    const last = open?.sent.at(-1);
    const send = (sql: string) => {
      const mine =
        open && !(open.own && at - (last?.at ?? open.at) > REST_MS)
          ? open
          : this.begin(thread, thread || "The application", true, at);
      this.count++;
      mine.sent.push({ n: l.n, at, sql: sql.trim(), values: [], sets: 1 });
      return true;
    };
    if (kind === "SQL") return send(message);
    if (kind === "JdbcTemplate") {
      const m =
        /^Executing (?:prepared )?SQL (?:query|statement|update|batch update)\s*\[(.*)\]\s*$/s.exec(
          message,
        );
      return m ? send(m[1] ?? "") : false;
    }
    if (!last) return false;
    const m =
      kind === "bind"
        ? /^binding parameter \((\d+):([\w ]+?)\) <- \[(.*)$/s.exec(message)
        : kind === "BasicBinder"
          ? /^binding parameter \[(\d+)\] as \[(\w+)\] - \[(.*)$/s.exec(message)
          : /^Setting SQL statement parameter value: column index (\d+), parameter value \[(.*)\], value class \[([^\]]*)\]/s.exec(
              message,
            );
    if (!m) return false;
    const jdbc = kind === "StatementCreatorUtils";
    const i = Number(m[1]) - 1;
    const type = (jdbc ? (m[3] ?? "").replace(/^.*\./, "") : (m[2] ?? "")).toUpperCase();
    const raw = jdbc ? (m[2] ?? "") : (m[3] ?? "").replace(/\]\s*$/, "");
    // A text over several lines is cut by the log: it is not all here.
    const whole = jdbc || /\]\s*$/.test(m[3] ?? "");
    if (i === 0 && last.values.length) {
      last.sets++;
      last.values = [];
    }
    last.values[i] = { type, value: raw === "null" ? null : whole ? raw : undefined };
    return true;
  }
}

const PLAIN =
  /^(BIGINT|INTEGER|INT|SMALLINT|TINYINT|DECIMAL|NUMERIC|DOUBLE|FLOAT|REAL|LONG|SHORT|BYTE|BIGDECIMAL|BIGINTEGER)$/;
const HARD = /BLOB|BINARY|ARRAY|^OBJECT|\[\]|STRUCT|BYTES/;
/** The statement with its values where it has `?`; one that is not known stays a parameter. */
export function filled(s: Pick<Sent, "sql" | "values">): string {
  let i = 0;
  return s.sql.replace(/--[^\n]*|\/\*[\s\S]*?\*\/|'(?:[^']|'')*'|"[^"]*"|\?/g, (m) => {
    if (m !== "?") return m;
    const v = s.values[i++];
    if (!v || v.value === undefined || HARD.test(v.type)) return "?";
    if (v.value === null) return "null";
    if (PLAIN.test(v.type) && /^-?\d+(\.\d+)?([eE][+-]?\d+)?$/.test(v.value)) return v.value;
    if (/^(BOOLEAN|BIT)$/.test(v.type) && /^(true|false)$/i.test(v.value)) return v.value;
    // `2026-12-25T10:00:01.5Z`: every database reads it with a space.
    const time =
      /^(\d{4}-\d\d-\d\d)T(\d\d:\d\d(?::\d\d(?:\.\d+)?)?)(Z|[+-]\d\d:\d\d)?(\[.*\])?$/.exec(
        v.value,
      );
    const text =
      time && !/CHAR|STRING/.test(v.type)
        ? `${time[1]} ${time[2]}${(time[3] ?? "").replace("Z", "+00:00")}`
        : v.value;
    return `'${text.replace(/'/g, "''")}'`;
  });
}

/** One line of Hibernate, laid out as one writes it. */
export function laidOut(sql: string): string {
  let deep = 0;
  return sql
    .replace(
      /'(?:[^']|'')*'|"[^"]*"|[()]|\s+(?=(?:from|(?:left |right |inner |cross |full )?(?:outer )?join|where|group by|order by|having|union|values|set|offset|fetch first|limit)\b)/gi,
      (m, at: number) => {
        if (m === "(") deep++;
        else if (m === ")") deep--;
        else if (/^\s/.test(m)) {
          // `left join`: not again before `join`, and not `for update of … from`.
          const after = /(?:left|right|inner|cross|full|outer|delete|extract)$/i.test(
            sql.slice(0, at),
          );
          return deep > 0 || after ? m : "\n";
        }
        return m;
      },
    )
    .trim();
}

export interface Told {
  sql: string;
  /** In the order they were sent. */
  all: Sent[];
}
/** Equal statements of a request together, in the order they came first. */
export function together(r: Request): Told[] {
  const by = new Map<string, Told>();
  for (const s of r.sent) {
    const t = by.get(s.sql);
    if (t) t.all.push(s);
    else by.set(s.sql, { sql: s.sql, all: [s] });
  }
  return [...by.values()];
}
/** So many equal reads in one request are rows fetched one by one. */
const MANY = 3;
export const oneByOne = (t: Told) =>
  t.all.length >= MANY && /^\s*(select|with)\b/i.test(t.sql) && t.all.some((s) => s.values.length);
/** `select … from orders where …`, short enough for one line. */
export const inShort = (sql: string) =>
  sql
    .replace(/\s+/g, " ")
    .replace(/^(select (?:distinct )?)(.{40,}?)( from )/i, "$1… from ")
    .slice(0, 300);
