/**
 * A pull request of one's own (U4e, ADR-0060): from a branch, with a title and
 * text to start from, what is in it, and who should look. The branch is pushed
 * with it when the server does not have it as it is here.
 */

import { createEffect, createMemo, createSignal, For, on, Show, untrack } from "solid-js";
import { failed, keysTick, remote, text } from "../core/access";
import { gitAgent, used } from "../core/agentPrefs";
import { NOBODY, type Writer, writersFor } from "../core/commitAgent";
import { ago } from "../core/estate";
import { closeView, openView } from "../core/layout";
import { baseOf, branchOf, firstWords } from "../core/newPull";
import { notify } from "../core/notify";
import { openWeb } from "../core/os";
import { match, openPicker } from "../core/palette";
import { bumpPulls, plain, remedy, showPull, type Trouble } from "../core/pulls";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import type { Branches } from "../editor/branches";
import { branchRules } from "../editor/gitActions";
import type { LogCommit } from "../editor/graph";
import { gitTick, setGitTick } from "../editor/state";
import { Icon } from "../kit/icons";
import { Markdown } from "../kit/Markdown";
import { Choice } from "./Choice";
import { type FileDiff, FileList } from "./commitDetail";
import type { ViewProps } from "./registry";

interface Person {
  id: string;
  login: string;
  name?: string | null;
}
interface Label {
  id: string;
  name: string;
}
interface Form {
  problem?: Trouble;
  server: string;
  repo: string;
  remote: string;
  from: string;
  me: string;
  default: string | null;
  templates: { name: string; body: string }[];
  people: Person[];
  more_people: boolean;
  labels: Label[];
  there: { number: number; url: string; title: string; base: string }[];
}
interface Inside {
  of: string;
  commits: LogCommit[];
  files: FileDiff[];
  from: string;
  message: string;
}
const COMMITS = 250;

/** What was typed, by folder and branch, until it is opened. */
const KEPT = "ui.pull.new";
type Words = { title: string; body: string };
const kept = (): Record<string, Words> => {
  try {
    return JSON.parse(localStorage.getItem(KEPT) ?? "{}");
  } catch {
    return {};
  }
};
function keep(id: string, w: Words | null) {
  const { [id]: _, ...rest } = kept();
  const all = Object.entries(w ? { ...rest, [id]: w } : rest).slice(-30);
  localStorage.setItem(KEPT, JSON.stringify(Object.fromEntries(all)));
}

export function NewPull(props: ViewProps) {
  const root = () => props.view.props?.root ?? "";
  const [branch, setBranch] = createSignal("");
  const [base, setBase] = createSignal("");
  const [title, setTitle] = createSignal("");
  const [body, setBody] = createSignal("");
  const [typed, setTyped] = createSignal(false);
  const [seen, setSeen] = createSignal(false);
  const [draft, setDraft] = createSignal(false);
  const [people, setPeople] = createSignal<Person[]>([]);
  const [labels, setLabels] = createSignal<Label[]>([]);
  const [busy, setBusy] = createSignal("");
  const [fault, setFault] = createSignal<Trouble | null>(null);
  const [tick, setTick] = createSignal(0);
  const web = (url: string) =>
    void openWeb(url).catch((e) => notify({ kind: "error", text: text(e) }));

  const [branches] = createRead(
    () => ({ root: root(), git: gitTick() }),
    async (q) => {
      const [b, rules] = await Promise.all([
        call<Branches>("git.branches", { root: q.root }),
        branchRules(),
      ]);
      return { b, rules };
    },
  );
  const known = () => (branches.error ? undefined : branches.latest);
  createEffect(() => {
    const k = known();
    if (k && !untrack(branch)) setBranch(branchOf(k.b, props.view.props?.branch)?.name ?? "");
  });
  const local = createMemo(() => known()?.b.local.find((x) => x.name === branch()));

  const [asked] = createRead(
    () => {
      const b = branch();
      return b ? { root: root(), branch: b, keys: keysTick(), tick: tick() } : null;
    },
    async (q) => ({
      of: q.branch,
      ...(await call<Form>("pulls.new", { root: q.root, branch: q.branch }, 60_000)),
    }),
  );
  const form = () => {
    const f = asked.error ? undefined : asked.latest;
    return f && !f.problem && f.of === branch() ? f : undefined;
  };
  const trouble = (): Trouble | null =>
    fault() ??
    (asked.error
      ? { kind: "refused", message: text(asked.error) }
      : asked.latest?.of === branch()
        ? (asked.latest.problem ?? null)
        : null);

  /** Branches the server has, by its word for them. */
  const bases = createMemo(() => {
    const on = `${form()?.remote ?? "origin"}/`;
    return (known()?.b.remote ?? [])
      .filter((x) => x.name.startsWith(on))
      .map((x) => x.name.slice(on.length));
  });
  createEffect(
    on([branch, form, bases], ([b, f, all]) => {
      const k = known();
      if (!b || !f || !k) return;
      const now = untrack(base);
      if (!now || now === b) setBase(baseOf(b, k.rules, all, f.default));
    }),
  );

  const [inside] = createRead(
    () => {
      const [f, b, into] = [form(), local(), base()];
      if (!f || !b || !into || !bases().includes(into)) return null;
      return { root: root(), from: `${f.remote}/${into}`, to: b.name, sha: gitTick() };
    },
    async (q): Promise<Inside> => {
      const [l, d] = await Promise.all([
        call<{ commits: LogCommit[] }>("git.log", {
          root: q.root,
          rev: `${q.from}..${q.to}`,
          limit: COMMITS,
        }),
        call<{ files: FileDiff[]; base: string | null }>(
          "git.diff",
          { root: q.root, from: q.from, to: q.to, merge_base: true, context: 0 },
          60_000,
        ),
      ]);
      const [one] = l.commits;
      const message =
        l.commits.length === 1 && one
          ? (
              await call<{ message: string }>("git.show", {
                root: q.root,
                rev: one.sha,
                context: 0,
              })
            ).message
          : "";
      return {
        of: `${q.from}..${q.to}`,
        commits: l.commits,
        files: d.files,
        from: d.base ?? "",
        message,
      };
    },
  );
  const now = () => {
    const i = inside.error ? undefined : inside.latest;
    return i?.of === `${form()?.remote}/${base()}..${branch()}` ? i : undefined;
  };
  const id = () => `${root()}|${branch()}`;
  // Words of the person stay; words of ours follow what is chosen.
  createEffect(
    on([branch, now], ([b, i], before) => {
      if (before && before[0] !== b) setTyped(false);
      const mine = b ? kept()[id()] : undefined;
      if (mine && !untrack(typed)) {
        setTitle(mine.title);
        setBody(mine.body);
        setTyped(true);
      }
      if (!i || untrack(typed)) return;
      const w = firstWords(b, i.commits, i.message, form()?.templates[0]?.body ?? "");
      setTitle(w.title);
      setBody(w.body);
    }),
  );
  const write = (w: Partial<Words>) => {
    if (w.title !== undefined) setTitle(w.title);
    if (w.body !== undefined) setBody(w.body);
    setTyped(true);
    keep(id(), { title: title(), body: body() });
  };

  // An agent may write it: the one of the settings for Git.
  const [writers] = createRead(
    () => ({ root: root(), set: gitAgent(), used: used() }),
    async (q) =>
      q.set === NOBODY || !q.root ? [] : await writersFor(q.root, q.set).catch((): Writer[] => []),
  );
  const [writing, setWriting] = createSignal(false);
  const writeIt = async (by: Writer) => {
    const [of, before] = [id(), { title: title(), body: body() }];
    const mine = typed();
    setWriting(true);
    try {
      const w = await call<Words & { stopped?: boolean }>(
        "ai.pull.draft",
        {
          root: root(),
          base: `${form()?.remote ?? "origin"}/${base()}`,
          branch: branch(),
          agent: by.id,
          template: form()?.templates[0]?.body ?? "",
          begun: mine ? `${before.title}\n\n${before.body}`.trim() : "",
        },
        300_000,
      );
      // Another branch by now: the words are not for it.
      if (w.stopped || id() !== of) return;
      const use = () => write({ title: w.title, body: w.body });
      if (title() === before.title && body() === before.body) use();
      else
        notify({
          kind: "info",
          text: `${by.name} has a text: ${w.title}`,
          actions: [{ label: "Use it", run: use }],
        });
    } catch (e) {
      failed(e);
    } finally {
      setWriting(false);
    }
  };

  const twin = () => form()?.there.find((p) => p.base === base());
  const unsent = () => {
    const b = local();
    return !b ? 0 : !b.upstream || b.upstream_gone ? -1 : b.ahead;
  };
  /** The base as this folder knows it; without that nobody can say what is in it. */
  const here = () => bases().includes(base());
  const fetchBase = async () => {
    setBusy("Fetching…");
    try {
      await remote("git.fetch", { root: root() }, () => void fetchBase());
      setGitTick((n) => n + 1);
    } catch (e) {
      failed(e);
    }
    setBusy("");
  };
  /** Why it cannot be opened as it stands; nothing when it can. */
  const missing = () => {
    if (!form() || !local()) return "";
    if (!base()) return "Choose the branch it goes into.";
    if (!here()) return "";
    if (base() === branch()) return "A branch cannot go into itself.";
    if (now() && !now()?.commits.length) return `Everything here is already in ${base()}.`;
    if (unsent() && !local()?.worktree)
      return `${branch()} has commits the server does not have. Switch to it, or push it, first.`;
    if (local()?.behind && unsent())
      return `The server has commits of ${branch()} that are not here. Pull first.`;
    if (!title().trim()) return "It needs a title.";
    return "";
  };

  const send = async () => {
    const [f, b, i] = [form(), local(), now()];
    if (!f || !b || !i || missing()) return;
    setFault(null);
    try {
      if (unsent()) {
        setBusy("Pushing…");
        const done = await remote<{ protected?: string; blocked?: string; message?: string }>(
          "git.push",
          { root: b.worktree ?? root() },
          () => void send(),
        );
        if (done.protected || done.blocked) {
          setBusy("");
          return setFault({
            kind: "refused",
            message:
              done.message ??
              `Your branch rules protect ${b.name}. Push it from Changes, or start a branch.`,
          });
        }
        setGitTick((n) => n + 1);
      }
      setBusy("Opening…");
      const head = i.commits[0]?.sha;
      const a = await call<{
        problem?: Trouble;
        number: number;
        was_there?: boolean;
        left?: string[];
      }>(
        "pulls.open",
        {
          root: root(),
          branch: b.name,
          head,
          base: base(),
          title: title(),
          body: body(),
          draft: draft(),
          reviewers: people().map((p) => p.id),
          labels: labels().map((l) => l.id),
        },
        120_000,
      );
      if (a.problem) setFault(a.problem);
      else {
        keep(id(), null);
        for (const w of a.left ?? []) notify({ kind: "error", text: w });
        notify({
          kind: "success",
          text: a.was_there
            ? `#${a.number} was open for ${b.name} already.`
            : `Opened ${f.repo.split("/").pop()} #${a.number}.`,
        });
        bumpPulls();
        showPull({ root: root(), number: a.number, repo: f.repo });
        return closeView(props.view.id);
      }
    } catch (e) {
      failed(e);
    }
    setBusy("");
  };

  const toggle = <T extends { id: string }>(list: T[], x: T) =>
    list.some((y) => y.id === x.id) ? list.filter((y) => y.id !== x.id) : [...list, x];
  const pickPeople = (found?: Person[], of = "") =>
    openPicker({
      title: of ? `People like “${of}”` : "Ask for a review",
      placeholder: "Name or login",
      items: (q) => [
        ...(found ?? form()?.people ?? [])
          .filter((p) => match(q, `${p.login} ${p.name ?? ""}`))
          .map((p) => ({
            id: p.id,
            label: p.login,
            description: [people().some((x) => x.id === p.id) ? "chosen" : "", p.name ?? ""]
              .filter(Boolean)
              .join(" · "),
            run: () => setPeople(toggle(people(), p)),
          })),
        ...(form()?.more_people && !found && q.trim()
          ? [
              {
                id: "+more",
                label: `Look for “${q.trim()}” on the server`,
                icon: "search" as const,
                run: () => void findPeople(q.trim()),
              },
            ]
          : []),
      ],
      asTyped: true,
    });
  const findPeople = async (q: string) => {
    try {
      const a = await call<{ people?: Person[]; problem?: Trouble }>(
        "pulls.people",
        { root: root(), text: q },
        60_000,
      );
      if (a.problem) return setFault(a.problem);
      const all = (a.people ?? []).filter((p) => p.login !== form()?.me);
      if (all.length) pickPeople(all, q);
      else notify({ kind: "info", text: `Nobody like “${q}” can review here.` });
    } catch (e) {
      notify({ kind: "error", text: text(e) });
    }
  };
  const pickLabels = () =>
    openPicker({
      title: "Labels",
      placeholder: "Name",
      items: () =>
        (form()?.labels ?? []).map((l) => ({
          id: l.id,
          label: l.name,
          description: labels().some((x) => x.id === l.id) ? "chosen" : undefined,
          run: () => setLabels(toggle(labels(), l)),
        })),
    });
  const Chosen = (p: { name: string; drop: () => void }) => (
    <span class="chip">
      {p.name}
      <button type="button" class="newpull-drop" aria-label={`Without ${p.name}`} onClick={p.drop}>
        <Icon name="close" size={12} />
      </button>
    </span>
  );
  const openFile = (f: FileDiff) =>
    openView("diff", {
      props: {
        title: `${f.path.split("/").pop()} (${branch()})`,
        mode: "commit",
        root: root(),
        path: f.path,
        old: f.old_path ?? f.path,
        rev: now()?.commits[0]?.sha ?? branch(),
        base: now()?.from ?? "",
        name: branch(),
        baseName: base(),
      },
    });

  return (
    <div class="pull newpull">
      <header class="pull-head">
        <div class="newpull-way">
          <Choice
            label="Branch"
            value={branch()}
            choose={(v) => {
              setBranch(v);
              setFault(null);
            }}
            options={(known()?.b.local ?? []).map((x) => ({
              value: x.name,
              label: x.name,
              meta: x.current ? "here" : ago(x.date),
            }))}
          />
          <span class="fg3">into</span>
          <Choice
            label="Into"
            value={base()}
            choose={setBase}
            options={bases().map((x) => ({ value: x, label: x }))}
          />
          <span class="meta truncate">
            {form()
              ? `${form()?.repo}${form()?.from === form()?.repo ? "" : `, from ${form()?.from}`}`
              : ""}
          </span>
        </div>
      </header>
      <Show when={trouble()}>
        {(t) => {
          const again = () => {
            setFault(null);
            setTick(tick() + 1);
          };
          const fix = () => remedy(t(), asked.latest?.server ?? "", again);
          return (
            <div class="pull-trouble">
              <Icon name="warning" size={14} />
              <span class="grow">{plain(t().message)}</span>
              <button type="button" class="btn sm" onClick={() => fix().run()}>
                {fix().label}
              </button>
            </div>
          );
        }}
      </Show>
      <Show when={branches.error}>
        <div class="view-empty">{text(branches.error)}</div>
      </Show>
      <Show
        when={form()}
        fallback={
          <Show when={asked.loading || branches.loading}>
            <div class="view-empty">Asking the server…</div>
          </Show>
        }
      >
        {(f) => (
          <div class="pull-body scroll">
            <Show when={twin()}>
              {(t) => (
                <div class="pull-trouble">
                  <Icon name="pull" size={14} />
                  <span class="grow">
                    #{t().number} is open for this branch already: {t().title}
                  </span>
                  <button
                    type="button"
                    class="btn sm"
                    onClick={() => showPull({ root: root(), number: t().number, repo: f().repo })}
                  >
                    Show it
                  </button>
                </div>
              )}
            </Show>
            <form
              class="newpull-form"
              onSubmit={(e) => {
                e.preventDefault();
                void send();
              }}
            >
              <input
                class="input"
                aria-label="Title"
                placeholder="Title"
                value={title()}
                onInput={(e) => write({ title: e.currentTarget.value })}
              />
              <div class="newpull-line">
                <div class="segmented">
                  <For each={[false, true]}>
                    {(as) => (
                      <button
                        type="button"
                        class="btn sm"
                        classList={{ on: seen() === as }}
                        aria-pressed={seen() === as}
                        onClick={() => setSeen(as)}
                      >
                        {as ? "As shown" : "Text"}
                      </button>
                    )}
                  </For>
                </div>
                <Show when={f().templates.length > 1}>
                  <Choice
                    label="Template"
                    value=""
                    choose={(n) =>
                      write({ body: f().templates.find((t) => t.name === n)?.body ?? body() })
                    }
                    options={[
                      { value: "", label: "Use a template" },
                      ...f().templates.map((t) => ({ value: t.name, label: t.name })),
                    ]}
                  />
                </Show>
                <Show when={writers.latest?.[0]}>
                  {(by) => (
                    <Show
                      when={!writing()}
                      fallback={
                        <button
                          type="button"
                          class="btn sm"
                          onClick={() => void call("ai.git.stop", { root: root() }).catch(failed)}
                        >
                          Stop writing
                        </button>
                      }
                    >
                      <button
                        type="button"
                        class="btn sm"
                        disabled={!!busy() || !now()?.commits.length}
                        title={`${by().name} writes title and text from the commits and what they change`}
                        onClick={() => void writeIt(by())}
                      >
                        {typed() ? "Rewrite" : "Write it"}
                      </button>
                    </Show>
                  )}
                </Show>
              </div>
              <Show
                when={seen()}
                fallback={
                  <textarea
                    class="input talk-field"
                    rows={12}
                    aria-label="Description"
                    placeholder="What it does, and why"
                    value={body()}
                    onInput={(e) => write({ body: e.currentTarget.value })}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) void send();
                    }}
                  />
                }
              >
                <div class="newpull-shown">
                  <Markdown text={body() || "No description."} open={web} />
                </div>
              </Show>
              <div class="newpull-line">
                <button type="button" class="btn sm" onClick={() => pickPeople()}>
                  Ask for a review…
                </button>
                <For each={people()}>
                  {(x) => <Chosen name={x.login} drop={() => setPeople(toggle(people(), x))} />}
                </For>
                <Show when={f().labels.length}>
                  <button type="button" class="btn sm" onClick={pickLabels}>
                    Labels…
                  </button>
                </Show>
                <For each={labels()}>
                  {(x) => <Chosen name={x.name} drop={() => setLabels(toggle(labels(), x))} />}
                </For>
              </div>
              <div class="newpull-line">
                <label class="newpull-tick">
                  <input
                    type="checkbox"
                    checked={draft()}
                    onChange={(e) => setDraft(e.currentTarget.checked)}
                  />
                  Draft, not ready for review
                </label>
                <span class="grow meta">{missing()}</span>
                <button
                  type="submit"
                  class="btn primary sm"
                  disabled={!!busy() || !now() || !!missing() || !!twin()}
                >
                  {busy() || (unsent() ? "Push and open pull request" : "Open pull request")}
                </button>
              </div>
            </form>
            <Show
              when={now()}
              fallback={
                <div class="pull-none">
                  <Show
                    when={here() || !base()}
                    fallback={
                      <>
                        {base()} of the server is not in this folder yet.{" "}
                        <button
                          type="button"
                          class="log-ref"
                          disabled={!!busy()}
                          onClick={() => void fetchBase()}
                        >
                          Fetch
                        </button>
                      </>
                    }
                  >
                    {inside.error
                      ? text(inside.error)
                      : inside.loading
                        ? "Looking what is in it…"
                        : ""}
                  </Show>
                </div>
              }
            >
              {(i) => (
                <>
                  <div class="newpull-part">
                    {i().commits.length === 1 ? "One commit" : `${i().commits.length} commits`}
                    <Show when={unsent()}>
                      <span class="fg3">
                        {" "}
                        · {unsent() < 0 ? "none pushed yet" : `${unsent()} not pushed yet`}
                      </span>
                    </Show>
                  </div>
                  <For each={i().commits.slice(0, 30)}>
                    {(c) => (
                      <div class="row pull-line">
                        <span class="mono fg3">{c.sha.slice(0, 8)}</span>
                        <span class="truncate grow">{c.subject}</span>
                        <span class="log-when">{ago(c.date)}</span>
                      </div>
                    )}
                  </For>
                  <Show when={i().commits.length > 30}>
                    <div class="pull-none">and {i().commits.length - 30} more</div>
                  </Show>
                  <FileList files={i().files} open={openFile} />
                </>
              )}
            </Show>
          </div>
        )}
      </Show>
    </div>
  );
}
