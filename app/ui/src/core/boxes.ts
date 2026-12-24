/** Containers as the engine tells them, in words, and what is done with them. */
export interface Container {
  id: string;
  container: string;
  /** Of a compose file, ours or `docker compose`'s own. */
  project?: string | null;
  service?: string | null;
  file?: string | null;
  health?: "healthy" | "unhealthy" | "starting" | null;
  image: string;
  state: string;
  status: string;
  ports: { container: string; host_port?: number | null }[];
}
export interface Use {
  container: string;
  cpu_percent: number;
  memory_bytes: number;
  memory_limit_bytes: number;
}

export const running = (c: Container) => c.state === "running";
/** It is there and can be stopped: also when paused or starting over and over. */
export const lives = (c: Container) => ["running", "paused", "restarting"].includes(c.state);
/** Codes a program ends with when it was told to: nothing went wrong. */
const TOLD_TO = [0, 130, 137, 143];

/** `Up 2 hours (healthy)`, `Exited (1) 3 days ago` … as one would say it. */
export function sayState(c: Container): { text: string; bad: boolean } {
  const code = Number(/\((\d+)\)/.exec(c.status)?.[1] ?? 0);
  const ago = /\)\s+(.+ ago)$/.exec(c.status)?.[1] ?? "";
  const up = /^Up (.+?)(?: \([^)]*\))?$/.exec(c.status)?.[1] ?? "";
  if (c.state === "restarting") return { text: `Fails and starts again, code ${code}`, bad: true };
  if (c.state === "paused") return { text: "Paused", bad: false };
  if (c.state === "running") {
    const long = up ? `Runs ${up.replace(/^About /, "about ").replace(/^Less /, "less ")}` : "Runs";
    if (c.health === "unhealthy") return { text: `${long}, not healthy`, bad: true };
    return { text: c.health === "starting" ? `${long}, not ready yet` : long, bad: false };
  }
  if (c.state === "created") return { text: "Never started", bad: false };
  if (c.state === "exited" || c.state === "dead") {
    const bad = !TOLD_TO.includes(code);
    return { text: [`Ended${bad ? ` with code ${code},` : ""}`, ago].join(" ").trim(), bad };
  }
  return { text: c.state, bad: false };
}

/** Ports of things a browser says nothing about: their address is copied. */
const NO_PAGE = new Set([
  22, 1433, 1521, 2181, 3306, 4317, 5005, 5432, 5672, 6379, 6432, 9042, 9092, 9093, 9094, 11211,
  27017, 29092, 50000,
]);
export interface Door {
  /** On this computer. */
  port: number;
  /** In the container. */
  inside: string;
  page: boolean;
}
export function doors(c: Container): Door[] {
  const all = new Map<number, Door>();
  for (const p of c.ports)
    if (p.host_port && !all.has(p.host_port)) {
      const [n = "", kind] = p.container.split("/");
      all.set(p.host_port, {
        port: p.host_port,
        inside: p.container,
        page: kind !== "udp" && !NO_PAGE.has(Number(n)),
      });
    }
  return [...all.values()];
}

export interface Group {
  name: string;
  file?: string | null;
  of: Container[];
}
/** By compose file, those that run first; the ones of no file last, under no name. */
export function grouped(all: Container[]): Group[] {
  const by = new Map<string, Group>();
  for (const c of all) {
    // Two files may have given their projects the same name.
    const key = c.project ? `${c.project}\n${c.file ?? ""}` : "";
    const g = by.get(key) ?? { name: c.project ?? "", file: c.file, of: [] };
    g.of.push(c);
    by.set(key, g);
  }
  const name = (c: Container) => c.service || c.container;
  const on = (g: Group) => Number(g.of.some(lives));
  for (const g of by.values())
    g.of.sort((a, b) => Number(lives(b)) - Number(lives(a)) || name(a).localeCompare(name(b)));
  return [...by.values()].sort(
    (a, b) => Number(!a.name) - Number(!b.name) || on(b) - on(a) || a.name.localeCompare(b.name),
  );
}

/** The port in the container a JVM waits on for a debugger, told in its options. */
export function debugPort(told: string[]): number | null {
  for (const t of told) {
    const m = /jdwp[=:]\S*?address=(?:[^,:\s]*:)?(\d+)/.exec(t);
    if (m) return Number(m[1]);
  }
  return null;
}
