/** The repositories of an organisation: found by name, and given a Git identity, one or many at once. */
import { createMemo, createSignal, For, Show } from "solid-js";
import { failed } from "../core/access";
import {
  forEach,
  type IdCheck,
  type Identity,
  identityOptions,
  idTick,
  setIdTick,
  whoText,
} from "../core/identity";
import { notify } from "../core/notify";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import { inUse, keep, takeName } from "../core/whoMenu";
import { Icon } from "../kit/icons";
import { Choice } from "./Choice";

export interface RepoHere {
  root: string;
  repo: string;
}
/** More than this are shown when asked for. */
const MOST = 10;
const OTHER = "?";
const count = (n: number) => `${n} ${n === 1 ? "repository" : "repositories"}`;
const last = (path: string) => path.split(/[\\/]/).filter(Boolean).pop() ?? path;

/** Those whose name or folder has every word. */
export function finding(repos: RepoHere[], words: string): RepoHere[] {
  const parts = words.toLowerCase().split(/\s+/).filter(Boolean);
  return repos.filter((r) => {
    const all = `${r.repo} ${last(r.root)}`.toLowerCase();
    return parts.every((p) => all.includes(p));
  });
}

function RepoRow(props: {
  r: RepoHere;
  identities: Identity[];
  many: boolean;
  chosen: boolean;
  flip: () => void;
}) {
  const [who] = createRead(
    () => ({ root: props.r.root, tick: idTick() }),
    (q) => call<IdCheck>("git.identity.check", { root: q.root }),
  );
  const c = () => (who.error ? null : who.latest);
  const now = () => {
    const x = c();
    return x ? inUse(x, props.identities) : undefined;
  };
  const byHand = () => c()?.rule?.scope === "worktree";
  const choose = async (id: string) => {
    const x = c();
    if (!x || id === OTHER || (id && id === now()?.id)) return;
    await keep(x, props.identities);
    await takeName(props.r.root, id || undefined);
  };
  const name = () => last(props.r.repo);
  return (
    <div class="acc-repo">
      <Show when={props.many}>
        <input
          type="checkbox"
          checked={props.chosen}
          aria-label={`Choose ${name()}`}
          onChange={() => props.flip()}
        />
      </Show>
      <Icon name="folder" size={13} class="fg3" />
      <div class="acc-text" title={props.r.root}>
        <span class="truncate">{name()}</span>
        <Show when={last(props.r.root) !== name()}>
          <span class="meta truncate">in {last(props.r.root)}</span>
        </Show>
      </div>
      <Show when={byHand()}>
        <span class="meta" title="Chosen for this one; it does not follow its organisation">
          its own
        </span>
      </Show>
      <Show when={who.error}>
        <span class="meta">not readable</span>
      </Show>
      <Show when={c()}>
        {(x) => (
          <div class="acc-pick">
            <Choice
              label={`Git identity of ${name()}`}
              value={now()?.id ?? OTHER}
              options={[
                ...(now()
                  ? []
                  : [
                      {
                        value: OTHER,
                        label: x().effective.email || x().effective.name || "None yet",
                        meta: "as Git is set up",
                      },
                    ]),
                ...(byHand() && x().by_rule
                  ? [
                      {
                        value: "",
                        label: "Follow the organisation",
                        meta: x().by_rule?.email ?? "",
                      },
                    ]
                  : []),
                ...identityOptions(props.identities),
              ]}
              choose={(id) => void choose(id)}
            />
          </div>
        )}
      </Show>
    </div>
  );
}

export function OrgRepos(props: { repos: RepoHere[]; identities: Identity[] }) {
  const [words, setWords] = createSignal("");
  const [all, setAll] = createSignal(false);
  const [chosen, setChosen] = createSignal<ReadonlySet<string>>(new Set());
  const [busy, setBusy] = createSignal(0);
  const sorted = createMemo(() =>
    [...props.repos].sort((a, b) => last(a.repo).localeCompare(last(b.repo))),
  );
  const found = createMemo(() => finding(sorted(), words()));
  const shown = () => (all() ? found() : found().slice(0, MOST));
  /** What is ticked and still there. */
  const picked = createMemo(() => props.repos.filter((r) => chosen().has(r.root)));
  const everyOne = () => found().length > 0 && found().every((r) => chosen().has(r.root));
  const flip = (roots: string[], on: boolean) => {
    const next = new Set(chosen());
    for (const r of roots) on ? next.add(r) : next.delete(r);
    setChosen(next);
  };
  const give = async (id: string) => {
    const identity = props.identities.find((i) => i.id === id);
    const roots = picked().map((r) => r.root);
    if (!identity || !roots.length || busy()) return;
    setBusy(roots.length);
    try {
      const bad = await forEach(roots, (root) =>
        call("git.identity.apply", { root, identity: id }),
      );
      const good = roots.length - bad;
      notify({
        kind: bad ? "error" : "success",
        text: `${good ? `New commits in ${count(good)} are made as ${whoText(identity)}.` : ""}${
          bad ? ` ${count(bad)} could not be changed.` : ""
        }`.trim(),
      });
      if (!bad) setChosen(new Set<string>());
    } catch (e) {
      failed(e);
    } finally {
      setBusy(0);
      setIdTick(idTick() + 1);
    }
  };
  return (
    <div class="acc-repos">
      <Show when={props.repos.length > 1}>
        <div class="acc-tools">
          <input
            type="checkbox"
            checked={everyOne()}
            aria-label={words() ? "Choose all that were found" : "Choose all repositories"}
            onChange={(e) =>
              flip(
                found().map((r) => r.root),
                e.currentTarget.checked,
              )
            }
          />
          <Show
            when={props.repos.length > 6}
            fallback={<span class="meta grow">{picked().length ? "" : "Choose several"}</span>}
          >
            <input
              class="input grow"
              placeholder={`Find in ${count(props.repos.length)}`}
              aria-label="Find a repository"
              value={words()}
              spellcheck={false}
              onInput={(e) => setWords(e.currentTarget.value)}
            />
          </Show>
          <Show when={picked().length}>
            <span class="meta" role="status">
              {busy() ? `Changing ${count(busy())}…` : `${picked().length} chosen`}
            </span>
            <Show
              when={props.identities.length}
              fallback={<span class="meta">Add a Git identity first</span>}
            >
              <div class="acc-pick">
                <Choice
                  label="Git identity of those chosen"
                  value=""
                  none="Set Git identity…"
                  options={identityOptions(props.identities)}
                  choose={(id) => void give(id)}
                />
              </div>
            </Show>
          </Show>
        </div>
      </Show>
      <For each={shown()} fallback={<div class="acc-none">No repository has that name.</div>}>
        {(r) => (
          <RepoRow
            r={r}
            identities={props.identities}
            many={props.repos.length > 1}
            chosen={chosen().has(r.root)}
            flip={() => flip([r.root], !chosen().has(r.root))}
          />
        )}
      </For>
      <Show when={found().length > MOST}>
        <button type="button" class="btn ghost sm acc-all" onClick={() => setAll(!all())}>
          {all() ? "Show fewer" : `Show all ${found().length}`}
        </button>
      </Show>
    </div>
  );
}
