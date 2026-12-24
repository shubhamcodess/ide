/**
 * HTTP requests to an application on this computer, as Spring's endpoints ask
 * for them. Only this computer is ever called; what was sent is kept until the
 * window of the program is closed, since headers often hold a password.
 */
import { createSignal, For, Show } from "solid-js";
import { createStore } from "solid-js/store";
import { openView } from "../core/layout";
import { call } from "../core/rpc";
import { alive, configs, message, refreshRuns, runs } from "../core/running";
import { bytes } from "../core/units";
import { copyText } from "../editor/gitActions";
import { Icon } from "../kit/icons";
import { Select } from "../kit/Select";

interface Answer {
  status: number;
  reason?: string | null;
  port: number;
  headers: [string, string][];
  body: string;
  binary: boolean;
  cut: boolean;
  bytes: number;
  ms: number;
}
interface Ask {
  /** A run, or `:8080`. */
  to: string;
  method: string;
  path: string;
  headers: string;
  body: string;
}
const [ask, setAsk] = createStore<Ask>({ to: "", method: "GET", path: "/", headers: "", body: "" });
const [answer, setAnswer] = createSignal<Answer | null>(null);
const [failed, setFailed] = createSignal("");
const [sending, setSending] = createSignal(false);
const [past, setPast] = createSignal<Ask[]>([]);

const METHODS = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];
const writes = (m: string) => ["POST", "PUT", "PATCH"].includes(m);

/** The running application whose folder holds this file. */
export const runOf = (file: string) => {
  const roots = new Map(configs().map((c) => [c.run, c.root]));
  return runs()
    .filter((r) => alive(r) && file.startsWith(`${roots.get(r.run) ?? "\u0000"}/`))
    .sort((a, b) => (roots.get(b.run)?.length ?? 0) - (roots.get(a.run)?.length ?? 0))[0];
};

/** Opens the window with an endpoint filled in. */
export async function askEndpoint(e: { method: string; path: string }, file: string, port: number) {
  await refreshRuns().catch(() => undefined);
  const method = METHODS.includes(e.method) ? e.method : "GET";
  setAsk({
    to: runOf(file)?.run ?? `:${port}`,
    method,
    path: e.path.startsWith("/") ? e.path : `/${e.path}`,
    headers: writes(method) && !ask.headers ? "Content-Type: application/json" : ask.headers,
    body: writes(method) ? ask.body || "{}" : ask.body,
  });
  setAnswer(null);
  setFailed("");
  openView("request", { singleton: true, where: "bottom" });
}

/** Opens the window for an application, with what was asked before. */
export async function askAt(run: string | undefined, port: number) {
  await refreshRuns().catch(() => undefined);
  setAsk("to", run ?? `:${port}`);
  setAnswer(null);
  setFailed("");
  openView("request", { singleton: true, where: "bottom" });
}

/** `Name: value` lines. */
export function headersIn(text: string): Record<string, string> {
  const out: Record<string, string> = {};
  for (const l of text.split("\n")) {
    const at = l.indexOf(":");
    if (at > 0) out[l.slice(0, at).trim()] = l.slice(at + 1).trim();
  }
  return out;
}
/** What the person still has to put in: `{id}`. */
export const gaps = (path: string) => path.match(/\{[^}]*\}/g) ?? [];

/** JSON on lines of its own; anything else as it came. */
export function pretty(body: string): string {
  if (!/^\s*[[{]/.test(body)) return body;
  try {
    return JSON.stringify(JSON.parse(body), null, 2);
  } catch {
    return body;
  }
}

async function send() {
  const open = gaps(ask.path);
  setAnswer(null);
  if (open.length) return setFailed(`Fill in ${open.join(" and ")} first.`);
  setFailed("");
  setSending(true);
  const now = { ...ask };
  setPast((l) => [now, ...l.filter((x) => JSON.stringify(x) !== JSON.stringify(now))].slice(0, 30));
  try {
    setAnswer(
      await call<Answer>(
        "run.request",
        {
          ...(now.to.startsWith(":") ? { port: Number(now.to.slice(1)) } : { run: now.to }),
          method: now.method,
          path: now.path.replace(/ /g, "%20"),
          headers: headersIn(now.headers),
          body: writes(now.method) || now.method === "DELETE" ? now.body : null,
        },
        70_000,
      ),
    );
  } catch (e) {
    setFailed(message(e));
  } finally {
    setSending(false);
  }
}

export function RequestView() {
  void refreshRuns().catch(() => undefined);
  const [side, setSide] = createSignal<"body" | "headers">("body");
  const go = (e: KeyboardEvent) => {
    if (
      e.key === "Enter" &&
      (e.metaKey || e.ctrlKey || e.currentTarget instanceof HTMLInputElement)
    ) {
      e.preventDefault();
      void send();
    }
  };
  const targets = () => {
    const live = runs().filter((r) => alive(r) && Object.keys(r.ports).length);
    const list = live.map((r) => ({
      id: r.run,
      label: `${r.name}, port ${r.ports.http ?? Object.values(r.ports)[0]}`,
    }));
    const own = ask.to.startsWith(":") ? ask.to : ":8080";
    return [...list, { id: own, label: `Port ${own.slice(1)}` }];
  };
  const good = () => (answer()?.status ?? 0) < 400;
  return (
    <div class="tests-view">
      <div class="hier-head">
        <Select
          label="Method"
          class="req-method"
          value={ask.method}
          options={METHODS.map((m) => ({ value: m, label: m }))}
          onChange={(v) => setAsk("method", v)}
        />
        <Select
          label="Application"
          value={targets().some((t) => t.id === ask.to) ? ask.to : (targets()[0]?.id ?? "")}
          options={targets().map((t) => ({ value: t.id, label: t.label }))}
          empty="Nothing runs"
          onChange={(v) => setAsk("to", v)}
        />
        <input
          class="input mono grow"
          aria-label="Path"
          placeholder="/path?name=value"
          value={ask.path}
          onInput={(e) => setAsk("path", e.currentTarget.value)}
          onKeyDown={go}
        />
        <button
          type="button"
          class="btn primary"
          disabled={sending()}
          onClick={() => {
            // The first is chosen on screen before it was ever picked.
            if (!targets().some((t) => t.id === ask.to)) setAsk("to", targets()[0]?.id ?? ":8080");
            void send();
          }}
        >
          {sending() ? "Sending…" : "Send"}
        </button>
      </div>
      <div class="tests-body">
        <div class="tests-list req-ask">
          <div class="req-part meta">Headers, one on a line</div>
          <textarea
            class="input mono"
            rows={3}
            spellcheck={false}
            aria-label="Headers"
            placeholder="Authorization: Bearer …"
            value={ask.headers}
            onInput={(e) => setAsk("headers", e.currentTarget.value)}
            onKeyDown={go}
          />
          <Show when={writes(ask.method) || ask.method === "DELETE"}>
            <div class="req-part meta">Body</div>
            <textarea
              class="input mono grow"
              spellcheck={false}
              aria-label="Body"
              value={ask.body}
              onInput={(e) => setAsk("body", e.currentTarget.value)}
              onKeyDown={go}
            />
          </Show>
          <Show when={past().length > 1}>
            <div class="req-part meta">Sent before</div>
            <div class="req-past">
              <For each={past()}>
                {(p) => (
                  <button type="button" class="row" onClick={() => setAsk({ ...p })}>
                    <span class="meta">{p.method}</span>
                    <span class="truncate mono">{p.path}</span>
                  </button>
                )}
              </For>
            </div>
          </Show>
        </div>
        <div class="run-main">
          <Show
            when={answer()}
            fallback={
              <div class="view-empty" classList={{ "req-bad": !!failed() }}>
                {failed() || (sending() ? "Waiting for the answer…" : "The answer comes here.")}
              </div>
            }
          >
            {(a) => (
              <>
                <div class="hier-head">
                  <span class={`run-mark ${good() ? "good" : "bad"}`}>
                    <Icon name={good() ? "check" : "error"} size={14} />
                  </span>
                  <span>
                    {a().status} {a().reason}
                  </span>
                  <span class="meta grow">
                    {a().ms} ms, {bytes(a().bytes)}
                    {a().cut ? ", cut at 4 MB" : ""}
                  </span>
                  <button
                    type="button"
                    class="find-toggle"
                    classList={{ on: side() === "body" }}
                    onClick={() => setSide("body")}
                  >
                    Answer
                  </button>
                  <button
                    type="button"
                    class="find-toggle"
                    classList={{ on: side() === "headers" }}
                    onClick={() => setSide("headers")}
                  >
                    Headers
                  </button>
                  <button
                    type="button"
                    class="find-toggle"
                    onClick={() => void copyText(pretty(a().body), "Answer copied")}
                  >
                    Copy
                  </button>
                </div>
                <div class="tests-says selectable">
                  <Show
                    when={side() === "body"}
                    fallback={
                      <pre>
                        {a()
                          .headers.map(([k, v]) => `${k}: ${v}`)
                          .join("\n")}
                      </pre>
                    }
                  >
                    <pre>
                      {a().binary ? "The answer is not text." : pretty(a().body) || "Empty."}
                    </pre>
                  </Show>
                </div>
              </>
            )}
          </Show>
        </div>
      </div>
    </div>
  );
}
