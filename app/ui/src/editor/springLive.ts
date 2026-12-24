/**
 * What a running Spring application says of itself through its actuator: the
 * beans it made, the settings it uses and where each came from, its mappings
 * and its health. Read when asked, from this computer only.
 */
import { call } from "../core/rpc";

export type LivePart = "beans" | "env" | "mappings" | "health";
export interface LiveLine {
  id: string;
  tag?: string;
  text: string;
  meta?: string;
  note?: string;
  bad?: boolean;
  /** The class it is made of, to go to its code. */
  type?: string;
}
export interface LiveGroup {
  name: string;
  lines: LiveLine[];
}

interface Answer {
  status: number;
  body: string;
}
type Obj = Record<string, unknown>;
const obj = (v: unknown): Obj => (v && typeof v === "object" ? (v as Obj) : {});
const str = (v: unknown) => (v == null ? "" : typeof v === "string" ? v : JSON.stringify(v));
const short = (t: string) => t.split(".").pop() ?? t;

/** The settings a start needs so that these parts answer; values stay masked by Spring. */
export const SHOWN = {
  "management.endpoints.web.exposure.include": "health,info,beans,env,mappings",
  "management.endpoint.health.show-details": "always",
};

export class NotShown extends Error {}

export async function readLive(run: string, part: LivePart): Promise<LiveGroup[]> {
  const a = await call<Answer>("run.request", { run, path: `/actuator/${part}` }, 60_000);
  // A service that is down answers 503 with what is wrong.
  if (a.status === 401 || a.status === 403)
    throw new Error("The application asks for a sign-in before it tells this.");
  if (a.status === 404) throw new NotShown("The application does not show this.");
  if (a.status !== 200 && !(part === "health" && a.status === 503))
    throw new Error(`The application answered ${a.status}.`);
  let body: Obj;
  try {
    body = obj(JSON.parse(a.body));
  } catch {
    throw new NotShown("Something else than Spring's actuator answers at /actuator.");
  }
  return READ[part](body);
}

/** Origin as people read it: `application.yml:12`. */
const from = (origin: unknown) => {
  const m = /\[([^\]]+)\](?: from [^ ]+)? - (\d+):\d+/.exec(str(origin));
  return m ? `${m[1]?.split("/").pop()}:${m[2]}` : "";
};

export const READ: Record<LivePart, (body: Obj) => LiveGroup[]> = {
  beans: (body) =>
    Object.entries(obj(body.contexts)).map(([name, c]) => ({
      name,
      lines: Object.entries(obj(obj(c).beans))
        .map(([bean, b]) => {
          const type = str(obj(b).type);
          const needs = (obj(b).dependencies as string[] | undefined)?.length ?? 0;
          return {
            id: `${name}/${bean}`,
            tag: str(obj(b).scope),
            text: bean,
            meta: type,
            note: needs ? `needs ${needs}` : "",
            type: type.split("$$")[0],
          };
        })
        // The person's own come before the framework's.
        .sort(
          (a, b) =>
            Number(/^org\.springframework/.test(a.meta)) -
              Number(/^org\.springframework/.test(b.meta)) || a.text.localeCompare(b.text),
        ),
    })),
  env: (body) => {
    const taken = new Set<string>();
    const profiles = (body.activeProfiles as string[] | undefined) ?? [];
    return [
      ...(profiles.length
        ? [
            {
              name: "Active profiles",
              lines: profiles.map((p) => ({ id: `p:${p}`, text: p })),
            },
          ]
        : []),
      ...((body.propertySources as Obj[] | undefined) ?? []).map((s) => ({
        name: str(s.name).replace(/^Config resource '(.*)'.*$/, "$1"),
        lines: Object.entries(obj(s.properties)).map(([key, v]) => {
          // Sources come strongest first: a later one with the same key is not used.
          const hidden = taken.has(key);
          taken.add(key);
          return {
            id: `${str(s.name)}/${key}`,
            text: key,
            meta: str(obj(v).value),
            note: hidden ? "overridden" : from(obj(v).origin),
          };
        }),
      })),
    ];
  },
  mappings: (body) =>
    Object.entries(obj(body.contexts)).flatMap(([name, c]) =>
      Object.values(obj(obj(c).mappings)).flatMap((servlets) =>
        Object.entries(obj(servlets)).flatMap(([servlet, list]) =>
          Array.isArray(list)
            ? [
                {
                  name: [name, servlet].join(" › "),
                  lines: (list as Obj[]).map((m, i) => {
                    const d = obj(m.details);
                    const on = obj(d.requestMappingConditions);
                    const h = obj(d.handlerMethod);
                    const type = str(h.className);
                    return {
                      id: `${name}/${servlet}/${i}`,
                      tag: ((on.methods as string[] | undefined) ?? []).join(", ") || "ANY",
                      text:
                        ((on.patterns as string[] | undefined) ?? []).join(", ") ||
                        str(m.predicate),
                      meta: type ? `${short(type)}.${str(h.name)}` : str(m.handler),
                      type,
                    };
                  }),
                },
              ]
            : [],
        ),
      ),
    ),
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
    return [
      {
        name: "Health",
        lines: [
          line("the application", body),
          ...Object.entries(obj(body.components)).map(([k, v]) => line(k, obj(v))),
        ],
      },
    ];
  },
};
