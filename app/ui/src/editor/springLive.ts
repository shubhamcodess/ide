/**
 * What a running Spring application says of itself through its actuator: the
 * addresses it answers, the beans it made, the settings it uses with where each
 * came from, and its health. Read when asked, from this computer only.
 */
import { call } from "../core/rpc";
import type { Config } from "../core/running";

export type LivePart = "mappings" | "beans" | "env" | "health";
export interface LiveLine {
  id: string;
  tag?: string;
  text: string;
  meta?: string;
  note?: string;
  /** What a hover adds. */
  hint?: string;
  bad?: boolean;
  /** Not in use: another source has the word. */
  dim?: boolean;
  /** The class it is made of, or that answers. */
  type?: string;
  /** The method of that class. */
  method?: string;
  /** The class whose method makes the bean. */
  maker?: string;
  /** An address one can ask: its first method and its path. */
  ask?: { method: string; path: string };
  /** The setting's file as Spring names it, and its line. */
  origin?: { file: string; line: number };
  /** Beans it needs and those that need it. */
  needs?: string[];
  usedBy?: string[];
}
export interface LiveGroup {
  name: string;
  /** Closed until one opens it. */
  quiet?: boolean;
  lines: LiveLine[];
}
/** What the configuration files say (`spring.values`). */
export interface ConfigValues {
  path: string;
  module: string | null;
  entries: { key: string; value: string; line: number; hidden: boolean }[];
}
export interface About {
  /** Whether a class is the project's own. */
  own: (type: string) => boolean;
  /** Before every path of the application. */
  context: string;
  files: ConfigValues[];
}

type Obj = Record<string, unknown>;
const obj = (v: unknown): Obj => (v && typeof v === "object" ? (v as Obj) : {});
const str = (v: unknown) => (v == null ? "" : typeof v === "string" ? v : JSON.stringify(v));
const list = (v: unknown) => (Array.isArray(v) ? (v as string[]) : []);
const short = (t: string) => t.split(".").pop()?.replaceAll("$", ".") ?? t;
/** Without what Spring adds to the classes it extends. */
const plain = (t: string) => t.split("$$")[0] ?? t;

const PARTS = ["health", "info", "beans", "env", "mappings"];
/** The settings a start needs so that all parts answer; what it showed before stays shown. */
export const shownWith = (already: string[]): Record<string, string> => ({
  "management.endpoints.web.exposure.include": [...new Set([...PARTS, ...already])].join(","),
  "management.endpoint.health.show-details": "always",
});

/** It does not tell this: without an actuator, or as it keeps it to itself. */
export class NotShown extends Error {
  constructor(
    readonly has: boolean,
    readonly shows: string[],
  ) {
    super("The application does not show this.");
  }
}

/** The package of the class it starts with: what is in it is the person's own. */
export function ownBy(main: string | null | undefined): (type: string) => boolean {
  const at = (main ?? "").lastIndexOf(".");
  const pack = at > 0 ? (main ?? "").slice(0, at + 1) : "";
  return (type) =>
    pack ? type.startsWith(pack) : !!type && !/^(org\.springframework|java|jakarta)\./.test(type);
}

interface Answer {
  status: number;
  body: string;
  cut?: boolean;
  context?: string;
  has: boolean;
  shows?: string[];
}
export async function readLive(c: Config, part: LivePart): Promise<LiveGroup[]> {
  const [a, files] = await Promise.all([
    call<Answer>("run.actuator", { run: c.run, part }, 60_000),
    part === "env"
      ? call<{ files: ConfigValues[] }>("spring.values", { root: c.root }, 60_000).then(
          (r) => r.files,
          () => [],
        )
      : [],
  ]);
  if (a.status === 401 || a.status === 403)
    throw new Error("The application asks for a sign-in before it tells this.");
  if (a.status === 404) throw new NotShown(a.has, a.shows ?? []);
  // A service that is down answers 503 with what is wrong.
  if (a.status !== 200 && !(part === "health" && a.status === 503))
    throw new Error(`The application answered ${a.status}.`);
  if (a.cut) throw new Error("The application says more than fits here.");
  let body: Obj;
  try {
    body = obj(JSON.parse(a.body));
  } catch {
    throw new NotShown(false, []);
  }
  // Several modules have files of the same name: those of the one that runs come first.
  const mine = [...files].sort(
    (x, y) => Number(y.module === c.module) - Number(x.module === c.module),
  );
  return READ[part](body, { own: ownBy(c.main), context: a.context ?? "", files: mine });
}

/** `class path resource [a/application.yml] - 12:9`: the file and the line, 1-based. */
export function originOf(origin: unknown): { file: string; line: number } | undefined {
  const m = /\[([^\]]+)\](?: from [^ ]+)? - (\d+):\d+/.exec(str(origin));
  return m?.[1] ? { file: m[1], line: Number(m[2]) } : undefined;
}
const base = (path: string) => path.split(/[\\/]/).pop() ?? path;
/** The file of the project a setting came from. */
export const fileOf = (o: { file: string } | undefined, files: ConfigValues[]) => {
  if (!o) return undefined;
  const name = o.file.replace(/^file:/, "").replaceAll("\\", "/");
  return (
    files.find((f) => name.endsWith(`/${f.path}`)) ??
    files.find((f) => f.path.endsWith(`/resources/${name}`)) ??
    files.find((f) => !name.includes("/") && base(f.path) === name)
  );
};

/** A list of the person's own, and one of the rest that waits closed. */
const two = (lines: (LiveLine & { own: boolean })[], own: string, rest: string): LiveGroup[] =>
  [
    { name: own, lines: lines.filter((l) => l.own) },
    { name: rest, quiet: lines.some((l) => l.own), lines: lines.filter((l) => !l.own) },
  ].filter((g) => g.lines.length);

/** The bean's class file, or the class whose method makes it. */
const madeIn = (resource: string) => {
  const m = /\[(.+)\.class\]/.exec(resource)?.[1];
  if (!m) return /^[\w.$]+$/.test(resource) ? resource : "";
  return m
    .replace(/^.*[\\/]classes[\\/](?:(?:java|kotlin)[\\/]main[\\/])?/, "")
    .replace(/[\\/]/g, ".");
};

export const READ: Record<LivePart, (body: Obj, about: About) => LiveGroup[]> = {
  mappings: (body, { own, context }) => {
    const lines = Object.entries(obj(body.contexts)).flatMap(([name, c]) =>
      Object.entries(obj(obj(c).mappings))
        .filter(([kind]) => /^dispatcher/.test(kind))
        .flatMap(([, servlets]) =>
          Object.entries(obj(servlets)).flatMap(([servlet, all]) =>
            (Array.isArray(all) ? (all as Obj[]) : []).map((m, i) => {
              const d = obj(m.details);
              const on = obj(d.requestMappingConditions);
              const h = obj(d.handlerMethod);
              const type = plain(str(h.className));
              const methods = list(on.methods);
              const paths = list(on.patterns);
              const path = paths[0] === undefined ? "" : `${context}${paths[0]}` || "/";
              const extra = [
                list(on.params).length ? `with ${list(on.params).join(", ")}` : "",
                (on.consumes as Obj[] | undefined)?.length
                  ? `takes ${(on.consumes as Obj[]).map((x) => str(x.mediaType)).join(", ")}`
                  : "",
                (on.produces as Obj[] | undefined)?.length
                  ? `gives ${(on.produces as Obj[]).map((x) => str(x.mediaType)).join(", ")}`
                  : "",
              ].filter(Boolean);
              return {
                id: `${name}/${servlet}/${i}`,
                tag: methods.join(", ") || "ANY",
                text: paths.map((p) => `${context}${p}` || "/").join(", ") || str(m.predicate),
                meta: [type ? `${short(type)}.${str(h.name)}` : "", ...extra]
                  .filter(Boolean)
                  .join("  ·  "),
                hint: str(m.handler),
                type,
                method: str(h.name),
                ...(path ? { ask: { method: methods[0] ?? "GET", path } } : {}),
                own: own(type),
              };
            }),
          ),
        ),
    );
    lines.sort((a, b) => a.text.localeCompare(b.text) || (a.tag ?? "").localeCompare(b.tag ?? ""));
    return two(lines, "Your endpoints", "From Spring and libraries");
  },
  beans: (body, { own }) => {
    const all = Object.values(obj(body.contexts)).flatMap((c) =>
      Object.entries(obj(obj(c).beans)).map(([name, b]) => [name, obj(b)] as const),
    );
    const usedBy = new Map<string, string[]>();
    for (const [name, b] of all)
      for (const d of list(b.dependencies)) usedBy.set(d, [...(usedBy.get(d) ?? []), name]);
    const lines = all.map(([name, b], i) => {
      const type = plain(str(b.type));
      const maker = plain(madeIn(str(b.resource)));
      const needs = list(b.dependencies);
      const users = usedBy.get(name) ?? [];
      const scope = str(b.scope);
      return {
        id: `${i}/${name}`,
        text: name,
        meta: [short(type), scope && scope !== "singleton" ? scope : ""]
          .filter(Boolean)
          .join("  ·  "),
        note: [
          needs.length ? `needs ${needs.length}` : "",
          users.length ? `used by ${users.length}` : "",
        ]
          .filter(Boolean)
          .join(", "),
        hint: [type, str(b.resource)].filter(Boolean).join("\n"),
        type,
        ...(maker && maker !== type ? { maker } : {}),
        needs,
        usedBy: users,
        own: own(type) || own(maker),
      };
    });
    lines.sort((a, b) => a.text.localeCompare(b.text));
    return two(lines, "Your beans", "From Spring and libraries");
  },
  env: (body, { files }) => {
    const winner = new Map<string, string>();
    const active = list(body.activeProfiles);
    const normal = list(body.defaultProfiles);
    const sources = ((body.propertySources as Obj[] | undefined) ?? []).map((s): LiveGroup => {
      const file = /^Config resource '(.*?)'/.exec(str(s.name))?.[1];
      const name = file
        ? (/\[([^\]]+)\]/.exec(file)?.[1] ?? file) +
          (/\((document #\d+)\)/.exec(str(s.name))?.[1]
            ? `, ${/\((document #\d+)\)/.exec(str(s.name))?.[1]}`
            : "")
        : (SOURCES[str(s.name)] ?? str(s.name));
      const lines = Object.entries(obj(s.properties)).map(([key, v]): LiveLine => {
        // Sources come strongest first: a later one with the same key is not used.
        const over = winner.get(key);
        if (over === undefined) winner.set(key, name);
        const origin = originOf(obj(v).origin);
        const told = str(obj(v).value);
        const masked = /^\*{3,}$/.test(told);
        const written = masked
          ? fileOf(origin, files)?.entries.find((e) => e.line + 1 === origin?.line)
          : undefined;
        return {
          id: `${str(s.name)}/${key}`,
          text: key,
          meta: written && !written.hidden ? written.value : masked ? "hidden" : told,
          note:
            over !== undefined
              ? `overridden by ${base(over)}`
              : origin
                ? `line ${origin.line}`
                : "",
          ...(masked && !(written && !written.hidden)
            ? { hint: "Spring keeps this value to itself." }
            : {}),
          ...(over !== undefined ? { dim: true } : {}),
          ...(origin ? { origin } : {}),
        };
      });
      return { name, quiet: !file && name !== SOURCES.commandLineArgs, lines };
    });
    const profiles = active.length ? active : normal;
    return [
      ...(profiles.length
        ? [
            {
              name: "Profiles",
              lines: profiles.map((p) => ({
                id: `p:${p}`,
                text: p,
                meta: active.length ? "active" : "used as none was chosen",
              })),
            },
          ]
        : []),
      // Files first: that is what one writes. Their order among each other stays.
      ...sources.filter((s) => !s.quiet && s.lines.length),
      ...sources.filter((s) => s.quiet && s.lines.length),
    ];
  },
  health: (body) => {
    const line = (name: string, c: Obj): LiveLine => ({
      id: name,
      tag: str(c.status),
      text: name,
      meta: Object.entries(obj(c.details))
        .map(([k, v]) => `${k}: ${str(v)}`)
        .join(", "),
      bad: c.status !== "UP" && c.status !== "UNKNOWN",
    });
    // Parts can have parts: the data sources of `db`.
    const within = (c: Obj, before = ""): LiveLine[] =>
      Object.entries(obj(c.components)).flatMap(([k, v]) => [
        line(`${before}${k}`, obj(v)),
        ...within(obj(v), `${before}${k} › `),
      ]);
    return [{ name: "Health", lines: [line("the application", body), ...within(body)] }];
  },
};
const SOURCES: Record<string, string> = {
  systemProperties: "JVM properties",
  systemEnvironment: "Environment variables",
  commandLineArgs: "Command line",
  servletContextInitParams: "Servlet parameters",
  servletConfigInitParams: "Servlet parameters",
  "server.ports": "Ports",
  applicationInfo: "About the application",
  defaultProperties: "Defaults in the code",
};
