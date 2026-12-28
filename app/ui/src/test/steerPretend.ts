/**
 * A window that is only pretended, for the trial of the rules on recordings
 * (northstar U7m) and their tests: the tree, the chosen row and the open file.
 */
import {
  type Area,
  foldersOf,
  type Order,
  parse,
  resolve,
  type Seen,
  type Spot,
} from "../core/steerRules";

export interface At {
  /** Folders that are open in the tree. */
  open?: string[];
  on?: string;
  file?: string;
  /** Names that stand there with numbers. */
  choices?: string[];
}
/** What was done, short enough to compare: "expand services/billing", "line 30". */
export type Done = string;

export class Pretend {
  readonly folders: string[];
  private open: Set<string>;
  private on?: string;
  private last?: Spot;
  private choices: Spot[];
  where: Area = "code";
  constructor(
    readonly files: string[],
    at: At = {},
  ) {
    this.folders = foldersOf(files);
    this.open = new Set(at.open);
    this.on = at.on;
    this.choices = (at.choices ?? []).map((path) => this.spot(path));
  }
  private spot = (path: string): Spot => ({ path, dir: this.folders.includes(path) });
  private rows(): Spot[] {
    const all = [...this.folders, ...this.files].sort();
    return all
      .filter((p) => {
        for (let at = p.lastIndexOf("/"); at > 0; at = p.lastIndexOf("/", at - 1))
          if (!this.open.has(p.slice(0, at))) return false;
        return true;
      })
      .map(this.spot);
  }
  seen(): Seen {
    return {
      rows: this.rows(),
      on: this.on ? this.spot(this.on) : undefined,
      last: this.last,
      files: this.files,
      folders: this.folders,
      choices: this.choices.length,
    };
  }
  private show(s: Spot) {
    for (let at = s.path.lastIndexOf("/"); at > 0; at = s.path.lastIndexOf("/", at - 1))
      this.open.add(s.path.slice(0, at));
    this.on = s.path;
    this.last = s;
  }
  private act(o: Order): Done {
    if (o.what === "pick") {
      const s = this.choices[(o.n ?? 0) - 1];
      this.choices = [];
      if (!s) return "none";
      this.show(s);
      return `pick ${s.path}`;
    }
    if (/^(folder|expand|collapse|file)$/.test(o.what)) {
      const list = resolve(o, this.seen());
      const [s] = list;
      if (!s) return `none ${o.name ?? ""}`.trim();
      if (list.length > 1) {
        this.choices = list;
        return `ask ${list.length}`;
      }
      this.show(s);
      this.where = s.dir ? "files" : "code";
      if (o.what === "expand" || (o.what === "file" && s.dir)) this.open.add(s.path);
      if (o.what === "collapse") this.open.delete(s.path);
      return `${o.what === "file" && s.dir ? "expand" : o.what} ${s.path}`;
    }
    if (o.where) this.where = o.where;
    if (o.what === "line") return `line ${o.n}`;
    if (o.what === "scroll") return `scroll ${o.where ? `${o.where} ` : ""}${o.way}`;
    if (o.what === "panel" || o.what === "hide" || o.what === "find") return `${o.what} ${o.id}`;
    return o.what;
  }
  /** Does what was said; nothing when a step fits no rule. */
  say(text: string): { done: Done[]; lost: string[] } {
    const p = parse(text, this.seen());
    const done: Done[] = [];
    for (const o of p.orders) {
      const d = this.act(o);
      done.push(d);
      if (/^(none|ask)/.test(d)) break;
    }
    return { done, lost: p.lost };
  }
}
