/** Containers one keeps as a setting: a database, a cache, a broker. */
import type { Var } from "./envText";

export interface Spec {
  name: string;
  image: string;
  env?: Record<string, string>;
  secret_env?: Record<string, string>;
  ports?: { container: number; host?: number | null }[];
  volumes?: { source?: string | null; target: string }[];
  memory_mb?: number | null;
  health?: { test: string[]; retries?: number } | null;
  ready?: { port?: number; log?: string } | null;
  [other: string]: unknown;
}
export interface Template {
  id: string;
  label: string;
  name: string;
  image: string;
  port: string;
  vars: [name: string, value: string, secret?: boolean][];
  /** Where it keeps its data. */
  data?: string;
  memory: number;
  /** Known to be ready by this command, or this line of its log. */
  health?: string;
  log?: string;
}
export const TEMPLATES: Template[] = [
  {
    id: "postgres",
    label: "PostgreSQL",
    name: "postgres",
    image: "postgres:17-alpine",
    port: "5432",
    vars: [
      ["POSTGRES_DB", "app"],
      ["POSTGRES_USER", "app"],
      ["POSTGRES_PASSWORD", "", true],
    ],
    data: "/var/lib/postgresql/data",
    memory: 256,
    // Over the network: while it sets itself up it answers only inside.
    health: 'pg_isready -h 127.0.0.1 -U "$POSTGRES_USER" -d "$POSTGRES_DB"',
  },
  {
    id: "mysql",
    label: "MySQL",
    name: "mysql",
    image: "mysql:8.4",
    port: "3306",
    vars: [
      ["MYSQL_DATABASE", "app"],
      ["MYSQL_ROOT_PASSWORD", "", true],
    ],
    data: "/var/lib/mysql",
    memory: 768,
    health: "mysqladmin ping -h 127.0.0.1 --silent",
  },
  {
    id: "mongo",
    label: "MongoDB",
    name: "mongo",
    image: "mongo:8",
    port: "27017",
    vars: [],
    data: "/data/db",
    memory: 512,
    health: "mongosh --quiet --eval 'db.runCommand({ ping: 1 }).ok'",
  },
  {
    id: "redis",
    label: "Redis",
    name: "redis",
    image: "redis:7-alpine",
    port: "6379",
    vars: [],
    data: "/data",
    memory: 128,
    health: "redis-cli ping",
  },
  {
    id: "kafka",
    label: "Kafka",
    name: "kafka",
    image: "apache/kafka:4.1.0",
    port: "9092",
    vars: [],
    memory: 1024,
    log: "Kafka Server started",
  },
  {
    id: "rabbit",
    label: "RabbitMQ",
    name: "rabbitmq",
    image: "rabbitmq:4-management-alpine",
    port: "5672, 15672",
    vars: [],
    data: "/var/lib/rabbitmq",
    memory: 384,
    health: "rabbitmq-diagnostics -q ping",
  },
];

export interface Form {
  /** The name it is saved under; "" for a new one. */
  before: string;
  name: string;
  image: string;
  ports: string;
  vars: Var[];
  data: string;
  memory: string;
  /** What the form does not show stays as it was. */
  rest: Spec;
}
export const formOf = (t: Template | undefined, taken: (name: string) => boolean): Form => {
  const base = t?.name ?? "container";
  let name = base;
  for (let n = 2; taken(name); n++) name = `${base}-${n}`;
  return {
    before: "",
    name,
    image: t?.image ?? "",
    ports: t?.port ?? "",
    vars: (t?.vars ?? []).map(([n, value, secret]) => ({
      name: n,
      value,
      secret: !!secret,
      kept: "",
    })),
    data: t?.data ?? "",
    memory: String(t?.memory ?? 512),
    rest: {
      name: "",
      image: "",
      ...(t?.health ? { health: { test: ["CMD-SHELL", t.health], retries: 12 } } : {}),
      ...(t?.log ? { ready: { log: t.log } } : {}),
    },
  };
};
export const formFrom = (s: Spec): Form => ({
  before: s.name,
  name: s.name,
  image: s.image,
  ports: (s.ports ?? [])
    .map((p) => (p.host && p.host !== p.container ? `${p.host}:${p.container}` : `${p.container}`))
    .join(", "),
  vars: [
    ...Object.entries(s.env ?? {}).map(([name, value]) => ({
      name,
      value,
      secret: false,
      kept: "",
    })),
    ...Object.entries(s.secret_env ?? {}).map(([name, kept]) => ({
      name,
      value: "",
      secret: true,
      kept,
    })),
  ],
  data: s.volumes?.find((v) => v.source === `${s.name}-data`)?.target ?? "",
  memory: String(s.memory_mb ?? 512),
  rest: s,
});

const NAME = /^[A-Za-z0-9][A-Za-z0-9_.-]{0,62}$/;
/** What is saved, and the values that go to the keychain; a sentence when something is wrong. */
export function specOf(f: Form): { spec: Spec; secrets: [key: string, value: string][] } | string {
  const name = f.name.trim();
  if (!NAME.test(name)) return "The name has letters, digits, dots and dashes only.";
  if (!f.image.trim()) return "Which image? For example postgres:17-alpine.";
  const ports: { container: number; host: number }[] = [];
  for (const p of f.ports.split(/[,\s]+/).filter(Boolean)) {
    const m = /^(?:(\d+):)?(\d+)$/.exec(p);
    const container = Number(m?.[2]);
    const host = Number(m?.[1] ?? m?.[2]);
    if (!m || [container, host].some((n) => n < 1 || n > 65535))
      return `“${p}” is not a port. Write 5432, or 5433:5432 to reach it on 5433.`;
    ports.push({ container, host });
  }
  const memory = Number(f.memory);
  if (!Number.isInteger(memory) || memory < 16) return "Memory is a number of MB, at least 16.";
  if (f.data.trim() && !f.data.trim().startsWith("/"))
    return "The folder for its data starts with a slash.";
  const env: Record<string, string> = {};
  const secret_env: Record<string, string> = {};
  const secrets: [string, string][] = [];
  for (const v of f.vars) {
    const n = v.name.trim();
    if (!n) continue;
    if (!v.secret) env[n] = v.value;
    else if (v.value) {
      const key = `${name}/${n}`.toLowerCase().replace(/[^a-z0-9._/-]/g, "_");
      secret_env[n] = key;
      secrets.push([key, v.value]);
    } else if (v.kept) secret_env[n] = v.kept;
    else return `${n} needs a value. It is kept in the keychain.`;
  }
  const had = `${f.before}-data`;
  const volumes = (f.rest.volumes ?? []).filter((v) => !f.before || v.source !== had);
  // Under another name it keeps the data it has.
  const source = f.before && f.rest.volumes?.some((v) => v.source === had) ? had : `${name}-data`;
  if (f.data.trim()) volumes.push({ source, target: f.data.trim() });
  return {
    spec: {
      ...f.rest,
      name,
      image: f.image.trim(),
      env,
      secret_env,
      ports,
      volumes,
      memory_mb: memory,
    },
    secrets,
  };
}
