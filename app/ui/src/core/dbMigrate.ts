/** Migrations of the project beside what has run in the database, and new ones (ADR-0083). */
import { goTo } from "../editor/goto";
import { ask, type Cell, type Conn, infos, plainly, roots, type Table, tables } from "./db";
import { whole } from "./dbSql";
import { notify } from "./notify";
import { openPicker } from "./palette";
import { call } from "./rpc";

export interface MigrationFile {
  path: string;
  kind: "versioned" | "repeatable" | "undo" | "changeset";
  /** The version, or the id of a changeset. */
  version: string;
  /** What it is about, or who wrote the changeset. */
  name: string;
  checksum: number | null;
  line: number;
}
export interface MigrationSet {
  /** The project it is in. */
  root: string;
  tool: "flyway" | "liquibase";
  module: string;
  dir: string;
  table: string;
  files: MigrationFile[];
  main: string | null;
  whole_folder: boolean;
}
export type State = "ran" | "waits" | "failed" | "changed" | "late" | "gone" | "before";
export interface Step {
  state: State;
  version: string;
  name: string;
  /** When it ran, and how long that took. */
  at: string | null;
  ms: number | null;
  file: MigrationFile | null;
}
export const SAYS: Record<State, [string, string]> = {
  ran: ["ran", ""],
  waits: ["waits", "It runs at the next start of the service"],
  failed: ["failed", "It broke off; the tool refuses to go on before that is repaired"],
  changed: ["changed", "The file is another one than the one that ran"],
  late: [
    "too late",
    "A later one has run already: Flyway refuses it unless out-of-order is allowed",
  ],
  gone: ["no file", "It ran here, but its file is not in this project"],
  before: ["not needed", "The database was taken over with a later version"],
};

const numbers = (v: string) =>
  v
    .split(/[._]/)
    .filter(Boolean)
    .map((n) => BigInt(n.replace(/\D/g, "") || "0"));
export function byVersion(a: string, b: string): number {
  const [x, y] = [numbers(a), numbers(b)];
  for (let i = 0; i < Math.max(x.length, y.length); i++) {
    const [m, n] = [x[i] ?? 0n, y[i] ?? 0n];
    if (m !== n) return m < n ? -1 : 1;
  }
  return 0;
}

export type Row = Record<string, string | null>;
const yes = (v: string | null | undefined) => /^(1|t|true|y|yes)$/i.test(v ?? "");

/** Files and history as one list, the last ones first. */
export function steps(set: Pick<MigrationSet, "tool" | "files">, rows: Row[] | null): Step[] {
  const step = (state: State, f: MigrationFile | null, r?: Row): Step => ({
    state,
    version: f?.version.replace(/_/g, ".") ?? r?.version ?? "",
    name: f?.name ?? r?.description ?? "",
    at: r?.installed_on ?? null,
    ms: r?.execution_time ? Number(r.execution_time) : null,
    file: f,
  });
  if (set.tool === "liquibase") {
    const left = [...(rows ?? [])];
    const base = (p: string) => p.replace(/^classpath:/, "").replace(/^.*\//, "");
    const list = set.files.map((f): Step => {
      const i = left.findIndex(
        (r) => r.id === f.version && r.author === f.name && base(r.filename ?? "") === base(f.path),
      );
      const [r] = i < 0 ? [] : left.splice(i, 1);
      return {
        state: r ? "ran" : "waits",
        version: f.version,
        name: f.name,
        at: r?.dateexecuted ?? null,
        ms: null,
        file: f,
      };
    });
    const gone = left.map(
      (r): Step => ({
        state: "gone",
        version: r.id ?? "",
        name: r.author ?? "",
        at: r.dateexecuted ?? null,
        ms: null,
        file: null,
      }),
    );
    // What waits stands on top, then the latest that ran.
    const all = [...list, ...gone];
    return [
      ...all.filter((s) => s.state === "waits"),
      ...all
        .filter((s) => s.state !== "waits")
        .sort((a, b) => (b.at ?? "").localeCompare(a.at ?? "")),
    ];
  }
  const last = new Map<string, Row>();
  let base: string | null = null;
  for (const r of rows ?? []) {
    if (/^(SCHEMA|DELETE)$/i.test(r.type ?? "")) {
      if (/^DELETE$/i.test(r.type ?? "")) last.delete(r.version ?? `R ${r.description}`);
      continue;
    }
    if (/^BASELINE$/i.test(r.type ?? "")) base = r.version ?? null;
    last.set(r.version ?? `R ${r.description}`, r);
  }
  const done = [...last.values()].filter((r) => r.version && !/^UNDO/i.test(r.type ?? ""));
  const top = done
    .map((r) => r.version ?? "")
    .sort(byVersion)
    .at(-1);
  const used = new Set<Row>();
  const versioned: Step[] = [];
  const repeated: Step[] = [];
  for (const f of set.files) {
    if (f.kind === "undo" || f.kind === "changeset") continue;
    const r =
      f.kind === "repeatable"
        ? last.get(`R ${f.name}`)
        : [...last.values()].find((r) => r.version && byVersion(r.version, f.version) === 0);
    if (r) used.add(r);
    const ran = r && !/^UNDO/i.test(r.type ?? "") ? r : undefined;
    const other = !!ran?.checksum && f.checksum !== null && Number(ran.checksum) !== f.checksum;
    const state: State = !ran
      ? f.kind === "versioned" && base && byVersion(f.version, base) <= 0
        ? "before"
        : f.kind === "versioned" && top && byVersion(f.version, top) < 0
          ? "late"
          : "waits"
      : !yes(ran.success)
        ? "failed"
        : /^BASELINE$/i.test(ran.type ?? "")
          ? "before"
          : other
            ? f.kind === "repeatable"
              ? "waits"
              : "changed"
            : "ran";
    (f.kind === "repeatable" ? repeated : versioned).push(step(state, f, ran));
  }
  for (const r of last.values())
    if (!used.has(r) && !/^(BASELINE|UNDO.*)$/i.test(r.type ?? ""))
      (r.version ? versioned : repeated).push(step(yes(r.success) ? "gone" : "failed", null, r));
  versioned.sort((a, b) => byVersion(b.version, a.version));
  return [...repeated, ...versioned];
}

/** The version after the last one, written as that one is. */
export function nextVersion(have: string[], now = new Date()): string {
  const last = [...have].sort(byVersion).at(-1);
  if (!last) return "1";
  const stamp = now.toISOString().replace(/\D/g, "");
  if (/^20\d{10}(\d\d)?$/.test(last)) return stamp.slice(0, last.length);
  const m = /^(.*?)(\d+)$/.exec(last);
  if (!m) return "1";
  const n = String(BigInt(m[2] ?? "0") + 1n);
  return `${m[1]}${n.padStart((m[2] ?? "").length, "0")}`;
}
const words = (s: string) =>
  s
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "_")
    .replace(/^_|_$/g, "");

/** The path and the text of a new migration. */
export function draft(
  set: Pick<MigrationSet, "tool" | "dir" | "files">,
  about: string,
  sql: string,
  /** Versions that the database knows; another branch may have been here. */
  ran: string[] = [],
  now = new Date(),
): { path: string; text: string } {
  const body = sql.trim() ? `${sql.trim()}\n` : "";
  if (set.tool === "flyway") {
    const own = set.files.filter((f) => f.kind === "versioned").map((f) => f.version);
    const v = nextVersion([...ran, ...own], now);
    return { path: `${set.dir}/V${v}__${words(about)}.sql`, text: body };
  }
  const ids = set.files.map((f) => f.version);
  const last = ids.at(-1) ?? "";
  const id = ids.length && ids.every((i) => /^\d+$/.test(i)) ? nextVersion(ids, now) : words(about);
  // Files that count: `003-add-code.sql`.
  const names = set.files.map((f) => f.path.replace(/^.*\//, ""));
  const led = names.map((n) => /^(\d+)([-_.])/.exec(n)).filter((m) => m !== null);
  const lead = led.length
    ? `${nextVersion(
        led.map((m) => m[1] ?? "0"),
        now,
      )}${led.at(-1)?.[2] ?? "-"}`
    : "";
  const author = set.files.filter((f) => f.version === last).at(-1)?.name || "dev";
  const file = set.files.filter((f) => /\.sql$/i.test(f.path) || led.length).at(-1)?.path;
  const dir = file ? file.replace(/\/[^/]*$/, "") : set.dir;
  return {
    path: `${dir}/${lead}${words(about)}.sql`,
    text: `--liquibase formatted sql\n\n--changeset ${author}:${id}\n${body}`,
  };
}

const inside = (dir: string, file: string) =>
  file.replace(/\\/g, "/").startsWith(`${dir.replace(/\\/g, "/").replace(/\/$/, "")}/`);

async function read(root: string): Promise<MigrationSet[]> {
  const r = await call<{ sets: Omit<MigrationSet, "root">[] }>("db.migrations", { root }, 60_000);
  return r.sets.map((s) => ({ ...s, root }));
}
/** The sets that are meant for one connection: those of its module, else of its project. */
export async function setsOf(c: Conn): Promise<MigrationSet[]> {
  const all = (await Promise.all(roots().map(read))).flat();
  const at = (s: MigrationSet) => (s.module ? `${s.root}/${s.module}` : s.root);
  const near = all.filter((s) => (c.file ? inside(at(s), c.file) : at(s).endsWith(`/${c.of}`)));
  if (near.length) return near;
  const home = c.file ?? (c.own?.root ? `${c.own.root}/x` : null);
  const beside = home ? all.filter((s) => inside(s.root, home)) : [];
  return beside.length ? beside : home ? [] : all.length === 1 ? all : [];
}
/** The one for a source file, to put a new migration in. */
export async function setFor(root: string, path: string): Promise<MigrationSet | null> {
  const all = await read(root);
  return all.find((s) => !s.module || inside(s.module, path)) ?? all[0] ?? null;
}

export const historyOf = (c: Conn, set: Pick<MigrationSet, "table">): Table | undefined => {
  const own = infos()[c.id]?.schema?.toLowerCase();
  const list = (tables()[c.id] ?? []).filter(
    (t) => t.name.toLowerCase() === set.table.toLowerCase(),
  );
  return list.find((t) => t.schema?.toLowerCase() === own) ?? list[0];
};
/** What the tool wrote down in the database; nothing where it never ran. */
export async function history(c: Conn, set: MigrationSet): Promise<Row[] | null> {
  const t = historyOf(c, set);
  if (!t) return null;
  const order = set.tool === "flyway" ? "installed_rank" : "orderexecuted";
  const q = infos()[c.id]?.quote ?? '"';
  // Flyway makes its names with quotes, Liquibase without.
  const by = set.tool === "flyway" && !/^(mysql|mariadb|sqlserver)$/.test(c.engine ?? "");
  const r = await ask<{ columns: { name: string }[]; rows: Cell[][] }>(c.id, "db.query", {
    query: `migrations-${set.table}`,
    sql: `select * from ${whole(t, q)} order by ${by ? `"${order}"` : order}`,
    limit: 5000,
    values: {},
  });
  return r.rows.map((row) =>
    Object.fromEntries(
      r.columns.map((k, i) => {
        const v = row[i] ?? null;
        return [k.name.toLowerCase(), v !== null && typeof v === "object" ? v.text : v];
      }),
    ),
  );
}

/** Asks for the name, makes the file and opens it. Nothing runs. */
export async function newMigration(c: Conn, set: MigrationSet, about: string, sql: string) {
  let ran: string[] = [];
  try {
    ran =
      set.tool === "flyway" ? ((await history(c, set)) ?? []).flatMap((r) => r.version ?? []) : [];
  } catch {
    // The files alone say the next version then.
  }
  const d = draft(set, about, sql, ran);
  openPicker({
    title: "New migration",
    placeholder: "Path in the project",
    initial: d.path,
    asTyped: true,
    items: (typed) => {
      const path = typed.trim().replace(/^[\\/]+/, "");
      if (!path) return [];
      return [
        {
          id: "make",
          label: `Make ${path.replace(/^.*\//, "")}`,
          description: "It runs at the next start of the service",
          run: () =>
            void call("file.create", { root: set.root, path, text: d.text })
              .then(() => {
                goTo(set.root, path, 1);
                if (set.tool === "liquibase" && !set.whole_folder)
                  notify({
                    kind: "info",
                    text: `Include it in ${set.main?.replace(/^.*\//, "") ?? "the changelog"}, or it does not run.`,
                  });
              })
              .catch((e) => notify({ kind: "error", text: plainly(e).text })),
        },
      ];
    },
  });
}
