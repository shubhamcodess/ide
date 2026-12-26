/**
 * So that a review runs: the run settings of the person's own folder of the
 * same repository, and the local files git leaves out, copied into the review.
 * Nothing secret goes to a fork's code unless the person ticks it.
 */
import { createSignal, For, onMount, Show } from "solid-js";
import { text } from "../core/access";
import { notify } from "../core/notify";
import type { Review } from "../core/review";
import { changedOnDisk } from "../core/reviewWork";
import { call } from "../core/rpc";
import {
  type Config,
  configs,
  freeName,
  type Profile,
  pick,
  profileOf,
  refreshRuns,
  saveProfile,
} from "../core/running";
import { Choice } from "./Choice";
import { holdsSecrets, movedTo } from "./reviewRuns";

interface Settings {
  fork: boolean;
  from: string | null;
  sources: { path: string; branch: string | null }[];
  files: { path: string; secret: boolean; state: "new" | "same" | "differs" | "link" }[];
}
interface Run {
  config: Config;
  profile: Profile;
  secret: boolean;
  /** One that starts the same is in the review already. */
  there: boolean;
}
const STATE = { new: "", same: "here already", differs: "differs here", link: "a link is there" };
const plural = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`;

export function ReviewSetup(props: { root: string; r: Review; close: () => void }) {
  const [found, setFound] = createSignal<Settings | null>(null);
  const [runs, setRuns] = createSignal<Run[]>([]);
  const [ticked, setTicked] = createSignal<ReadonlySet<string>>(new Set<string>());
  const [busy, setBusy] = createSignal(false);
  const [failed, setFailed] = createSignal("");

  const read = async (from?: string) => {
    try {
      const [q] = await Promise.all([
        call<Settings>("git.review.settings", { root: props.root, from }, 60_000),
        refreshRuns(),
      ]);
      const source = q.from;
      const here = configs().filter((c) => c.root.startsWith(props.root));
      const list = source
        ? await Promise.all(
            configs()
              .filter((c) => c.root === source || c.root.startsWith(`${source}/`))
              .map(async (config): Promise<Run> => {
                const profile = await profileOf(config);
                const root = movedTo(config.root, source, props.root);
                return {
                  config,
                  profile,
                  secret: holdsSecrets(profile),
                  there: here.some(
                    (h) =>
                      h.root === root &&
                      h.kind === config.kind &&
                      (h.main ?? "") === (config.main ?? "") &&
                      (h.module ?? "") === (config.module ?? "") &&
                      (h.method ?? "") === (config.method ?? ""),
                  ),
                };
              }),
          )
        : [];
      const open = (secret: boolean) => !(q.fork && secret);
      setRuns(list);
      setTicked(
        new Set([
          ...list
            .filter((r) => !r.there && r.config.kind !== "tests" && open(r.secret))
            .map((r) => `run:${r.config.run}`),
          ...q.files.filter((f) => f.state === "new" && open(f.secret)).map((f) => f.path),
        ]),
      );
      setFound(q);
    } catch (e) {
      setFailed(text(e));
    }
  };
  onMount(() => void read());

  const tick = (id: string, on: boolean) => {
    const next = new Set(ticked());
    if (on) next.add(id);
    else next.delete(id);
    setTicked(next);
  };

  const copy = async () => {
    const q = found();
    if (!q?.from) return;
    setBusy(true);
    try {
      const files = q.files.map((f) => f.path).filter((f) => ticked().has(f));
      const done = files.length
        ? await call<{ copied: string[]; left: { path: string; why: string }[] }>(
            "git.review.copy",
            { root: props.root, from: q.from, files },
            60_000,
          )
        : { copied: [], left: [] };
      const wanted = runs().filter((r) => ticked().has(`run:${r.config.run}`));
      const names = new Map<string, string>();
      for (const r of wanted) {
        let name = freeName(`${r.config.name}-pr-${props.r.number}`);
        while ([...names.values()].includes(name)) name = `${name}-2`;
        names.set(r.config.name, name);
      }
      let first: Config | undefined;
      for (const r of wanted) {
        const moved = movedTo(r.profile, q.from, props.root);
        const c = await saveProfile({
          ...moved,
          name: names.get(r.config.name) ?? r.config.name,
          depends_on: moved.depends_on.map((d) => names.get(d) ?? d),
          group: null,
        });
        if (c.kind !== "tests") first ??= c;
      }
      // The run button starts it from here on.
      if (first) pick(first);
      const what = [
        wanted.length ? plural(wanted.length, "run setting") : "",
        done.copied.length ? plural(done.copied.length, "file") : "",
      ].filter(Boolean);
      notify({
        kind: done.left.length ? "info" : "success",
        text: [
          what.length ? `Copied ${what.join(" and ")}.` : "Nothing was copied.",
          first ? `${first.name} is chosen: Run or Debug at the top starts it.` : "",
          ...done.left.map((l) => `${l.path}: ${l.why}.`),
        ]
          .filter(Boolean)
          .join(" "),
      });
      await changedOnDisk(props.root);
      props.close();
    } catch (e) {
      notify({ kind: "error", text: text(e) });
    }
    setBusy(false);
  };

  const Line = (p: { id: string; name: string; meta: string; secret: boolean; off: boolean }) => (
    <label class="review-pick" classList={{ off: p.off }} title={p.name}>
      <input
        type="checkbox"
        checked={ticked().has(p.id)}
        disabled={p.off}
        onChange={(e) => tick(p.id, e.currentTarget.checked)}
      />
      <span class="truncate grow">{p.name}</span>
      <Show when={p.secret}>
        <span class="chip warn">secrets</span>
      </Show>
      <span class="meta truncate">{p.meta}</span>
    </label>
  );

  return (
    <>
      <p class="fg2">
        Copies how you run this application in your own folder, so that you can run and debug the
        pull request. Your folder stays as it is.
      </p>
      <Show when={props.r.fork}>
        <p class="review-warn">
          This pull request comes from a fork. What you tick can be read by its code when it runs.
        </p>
      </Show>
      <Show when={failed()}>
        <p class="bad selectable">{failed()}</p>
      </Show>
      <Show when={found()} fallback={<p class="meta">{failed() ? "" : "Looking…"}</p>}>
        {(q) => (
          <Show
            when={q().sources.length}
            fallback={<p class="fg2">There is no other folder of this repository.</p>}
          >
            <div class="review-from">
              <span class="fg2">From</span>
              <Choice
                label="Copy from"
                value={q().from ?? ""}
                choose={(v) => void read(v)}
                options={q().sources.map((s) => ({
                  value: s.path,
                  label: s.path.split("/").pop() ?? s.path,
                  meta: s.branch ?? undefined,
                }))}
              />
            </div>
            <h3>Run settings</h3>
            <For
              each={runs()}
              fallback={
                <p class="meta">
                  None there yet. The green arrow beside a main method makes one here.
                </p>
              }
            >
              {(r) => (
                <Line
                  id={`run:${r.config.run}`}
                  name={r.config.name}
                  meta={
                    r.there
                      ? "here already"
                      : r.config.kind === "tests"
                        ? "tests"
                        : (r.config.main?.split(".").pop() ?? "")
                  }
                  secret={r.secret}
                  off={r.there}
                />
              )}
            </For>
            <h3>Local files that git leaves out</h3>
            <For
              each={q().files}
              fallback={<p class="meta">None there, such as .env or application-local.yml.</p>}
            >
              {(f) => (
                <Line
                  id={f.path}
                  name={f.path}
                  meta={STATE[f.state]}
                  secret={f.secret}
                  off={f.state !== "new"}
                />
              )}
            </For>
          </Show>
        )}
      </Show>
      <div class="review-foot">
        <button type="button" class="btn ghost" onClick={props.close}>
          Cancel
        </button>
        <button
          type="button"
          class="btn primary"
          disabled={!ticked().size || busy()}
          onClick={() => void copy()}
        >
          {busy() ? "Copying…" : `Copy ${ticked().size || ""}`}
        </button>
      </div>
    </>
  );
}
