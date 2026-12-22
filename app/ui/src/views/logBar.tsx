/** The filters above a history: each says what it is set to, and has a way back. */
import { Show } from "solid-js";
import { ago } from "../core/estate";
import { notify } from "../core/notify";
import { match, openPicker, type PickItem } from "../core/palette";
import { call } from "../core/rpc";
import { type Branches, said } from "../editor/branches";
import type { LogCommit } from "../editor/graph";
import { Icon } from "../kit/icons";

/** `Branch: main ▾ ×`; the × only while it leaves something out. */
export function Chip(props: {
  name: string;
  value: string;
  set: boolean;
  title: string;
  pick?: () => void;
  clear: () => void;
}) {
  return (
    <span class="log-chip" classList={{ set: props.set }}>
      <button
        type="button"
        title={props.title}
        disabled={!props.pick}
        onClick={() => props.pick?.()}
      >
        <span class="log-chip-name">{props.name}</span>
        <span class="truncate">{props.value}</span>
        <Show when={props.pick && !props.set}>
          <Icon name="chevron" size={12} />
        </Show>
      </button>
      <Show when={props.set}>
        <button
          type="button"
          class="log-chip-x"
          title={`Show all again (${props.name.toLowerCase()})`}
          aria-label={`Clear ${props.name.toLowerCase()}`}
          onClick={() => props.clear()}
        >
          <Icon name="close" size={12} />
        </button>
      </Show>
    </span>
  );
}

/** Whose history: every branch, the current one, or any branch or tag. */
export async function pickScope(
  root: string,
  now: string | null,
  to: { all: () => void; current: () => void; rev: (r: string) => void },
) {
  try {
    const [b, t] = await Promise.all([
      call<Branches>("git.branches", { root }),
      call<{ tags: { name: string; date: string }[] }>("git.tags", { root }),
    ]);
    const some = (group: string, list: { name: string; date: string }[]): PickItem[] =>
      list.map((x) => ({
        id: `${group}:${x.name}`,
        label: x.name,
        description: ago(x.date),
        group,
        icon: group === "Tags" ? "target" : "branch",
        run: () => to.rev(x.name),
      }));
    const rows: PickItem[] = [
      {
        id: "all",
        label: "All branches",
        description: "every commit, whichever branch it is on",
        icon: "layers",
        run: to.all,
      },
      {
        id: "current",
        label: now ? `Current branch (${now})` : "Current commit",
        description: "only what is on it; follows you when you switch",
        icon: "check",
        run: to.current,
      },
      ...some("Branches", b.local),
      ...some("On the server", b.remote),
      ...some("Tags", t.tags),
    ];
    openPicker({
      title: "Show the history of",
      placeholder: "Branch or tag",
      asTyped: true,
      items: (q) => rows.filter((r) => match(q.trim(), r.label)),
    });
  } catch (e) {
    notify({ kind: "error", text: said(e) });
  }
}

export function pickAuthor(seen: LogCommit[], then: (who: string) => void) {
  const count = new Map<string, { name: string; n: number }>();
  for (const c of seen) {
    const at = count.get(c.email) ?? { name: c.author, n: 0 };
    at.n++;
    count.set(c.email, at);
  }
  const people = [...count].sort((a, b) => b[1].n - a[1].n);
  openPicker({
    title: "Commits by",
    placeholder: "Name or email",
    asTyped: true,
    items: (q) => {
      const fits = people
        .filter(([mail, p]) => match(q.trim(), `${p.name} ${mail}`))
        .map(
          ([mail, p]): PickItem => ({
            id: mail,
            label: p.name,
            description: `${mail} · ${p.n}`,
            icon: "user",
            run: () => then(mail),
          }),
        );
      // Someone further back than what is read so far.
      if (q.trim())
        fits.push({
          id: "typed",
          label: `Anyone with “${q.trim()}” in the name or email`,
          icon: "search",
          run: () => then(q.trim()),
        });
      return fits;
    },
  });
}

export const TIMES = [
  { id: "1 day ago", label: "Last 24 hours" },
  { id: "7 days ago", label: "Last 7 days" },
  { id: "30 days ago", label: "Last 30 days" },
  { id: "6 months ago", label: "Last 6 months" },
  { id: "1 year ago", label: "Last year" },
];
export function pickTime(then: (since: string) => void) {
  openPicker({
    title: "Commits from",
    placeholder: "Pick one, or type a date like 2026-11-30",
    asTyped: true,
    items: (q) => {
      const t = q.trim();
      const rows: PickItem[] = TIMES.filter((x) => match(t, x.label)).map((x) => ({
        ...x,
        run: () => then(x.id),
      }));
      if (/^\d{4}-\d{2}-\d{2}$/.test(t))
        // Without a time Git means that day at the present hour.
        rows.unshift({ id: t, label: `Since ${t}`, run: () => then(`${t} 00:00`) });
      return rows;
    },
  });
}
export const timeLabel = (since: string) =>
  TIMES.find((x) => x.id === since)?.label ?? `Since ${since.replace(" 00:00", "")}`;

/** Text that a commit added or removed: asked for as a whole, since it reads all the code there was. */
export function pickChanged(now: string, then: (text: string) => void) {
  openPicker({
    title: "Commits that added or removed",
    placeholder: now ? `Now: ${now}` : "Code, such as retryCount( (capitals matter)",
    asTyped: true,
    items: (q) =>
      q.trim()
        ? [
            {
              id: "changed",
              label: `Find “${q.trim()}” in what commits changed`,
              icon: "search",
              run: () => then(q.trim()),
            },
          ]
        : [],
  });
}
