/** The parts of a request: parameters, headers, authorization, body. */
import { createMemo, createSignal, For, Index, type JSX, Match, Show, Switch } from "solid-js";
import { type Draft, edit } from "../core/http";
import {
  headersIn,
  KEPT,
  namesIn,
  notJson,
  type Pair,
  pair,
  paramsOf,
  pretty,
  prettyXml,
  withParams,
} from "../core/httpText";
import { pickFile } from "../core/os";
import { CodeBox } from "../kit/CodeBox";
import { Icon } from "../kit/icons";
import { Select } from "../kit/Select";

/** Rows of names and values with one empty row at the end to go on in. */
export function Pairs(props: {
  what: string;
  rows: Pair[];
  set: (rows: Pair[]) => void;
  /** What many pasted lines are. */
  pasted?: (text: string) => Pair[];
  files?: boolean;
}) {
  const rows = createMemo(() => [...props.rows, pair()]);
  const put = (at: number, change: Partial<Pair>) =>
    props.set(
      rows()
        .map((r, i) => (i === at ? { ...r, ...change } : { ...r }))
        .filter((r, i) => i < props.rows.length || r.name || r.value),
    );
  const paste = (e: ClipboardEvent) => {
    const text = e.clipboardData?.getData("text") ?? "";
    const list = props.pasted?.(text) ?? [];
    if (!list.length || (list.length < 2 && !/:\s/.test(text))) return;
    e.preventDefault();
    const own = props.rows.filter((r) => !list.some((l) => l.name === r.name));
    props.set([...own, ...list]);
  };
  const choose = async (at: number) => {
    const path = await pickFile();
    if (path) put(at, { value: path, file: true });
  };
  return (
    <div class="env-table req-pairs">
      <Index each={rows()}>
        {(r, i) => (
          <div class="env-row" classList={{ off: !r().on }}>
            <input
              type="checkbox"
              class="req-tick"
              checked={r().on}
              disabled={i === props.rows.length}
              aria-label={`Send ${r().name || "this one"}`}
              onChange={(e) => put(i, { on: e.currentTarget.checked })}
            />
            <input
              class="mono req-name"
              value={r().name}
              placeholder="Name"
              aria-label={`${props.what} name`}
              spellcheck={false}
              onInput={(e) => put(i, { name: e.currentTarget.value })}
              onPaste={paste}
            />
            <input
              class="mono"
              value={r().value}
              placeholder="Value"
              aria-label={`Value of ${r().name || props.what.toLowerCase()}`}
              spellcheck={false}
              onInput={(e) => put(i, { value: e.currentTarget.value })}
            />
            <Show when={props.files}>
              <button
                type="button"
                class="icon-btn"
                classList={{ on: !!r().file }}
                title={r().file ? "Its value is a file; a click makes it text" : "Choose a file"}
                aria-label="Choose a file"
                onClick={() => (r().file ? put(i, { file: false }) : void choose(i))}
              >
                <Icon name="file" size={13} />
              </button>
            </Show>
            <button
              type="button"
              class="icon-btn"
              classList={{ "req-gone": i === props.rows.length }}
              disabled={i === props.rows.length}
              title="Remove"
              aria-label={`Remove ${r().name}`}
              onClick={() => props.set(props.rows.filter((_, n) => n !== i))}
            >
              <Icon name="close" size={12} />
            </button>
          </div>
        )}
      </Index>
    </div>
  );
}

const AUTH = [
  { value: "none", label: "None" },
  { value: "bearer", label: "Bearer token" },
  { value: "basic", label: "User and password" },
  { value: "key", label: "API key" },
];
const BODY = [
  { value: "none", label: "None" },
  { value: "json", label: "JSON" },
  { value: "xml", label: "XML" },
  { value: "text", label: "Text" },
  { value: "form", label: "Form" },
  { value: "files", label: "Form with files" },
  { value: "file", label: "A file" },
];

function Row(props: { label: string; children: JSX.Element }) {
  return (
    // biome-ignore lint/a11y/noLabelWithoutControl: the control is what stands in it
    <label class="req-row">
      <span class="meta">{props.label}</span>
      {props.children}
    </label>
  );
}
function Auth(props: { d: Draft }) {
  const a = () => props.d.req.auth;
  const [seen, setSeen] = createSignal(false);
  const secret = (label: string) => (
    <Row label={label}>
      <input
        class="input mono grow"
        type={seen() || a().secret === KEPT || a().secret.includes("{{") ? "text" : "password"}
        autocomplete="off"
        spellcheck={false}
        value={a().secret}
        placeholder="Or a variable, like {{token}}"
        // What is kept is not shown, so it is replaced as a whole.
        onFocus={(e) => a().secret === KEPT && e.currentTarget.select()}
        onInput={(e) => {
          const secret = e.currentTarget.value;
          edit((r) => {
            r.auth.secret = secret;
          });
        }}
      />
      <Show when={a().secret && a().secret !== KEPT}>
        <button type="button" class="btn ghost sm" onClick={() => setSeen(!seen())}>
          {seen() ? "Hide" : "Show"}
        </button>
      </Show>
    </Row>
  );
  const text = (label: string, key: "user" | "name", place: string) => (
    <Row label={label}>
      <input
        class="input mono grow"
        spellcheck={false}
        autocomplete="off"
        value={a()[key]}
        placeholder={place}
        onInput={(e) => {
          const v = e.currentTarget.value;
          edit((r) => {
            r.auth[key] = v;
          });
        }}
      />
    </Row>
  );
  return (
    <div class="req-form">
      <Row label="Kind">
        <Select
          label="Authorization"
          value={a().kind || "none"}
          options={AUTH}
          onChange={(v) =>
            edit((r) => {
              r.auth.kind = v;
              if (v === "key" && !r.auth.name) r.auth.name = "X-Api-Key";
            })
          }
        />
      </Row>
      <Switch>
        <Match when={a().kind === "bearer"}>{secret("Token")}</Match>
        <Match when={a().kind === "basic"}>
          {text("User", "user", "Name")}
          {secret("Password")}
        </Match>
        <Match when={a().kind === "key"}>
          {text("Name", "name", "X-Api-Key")}
          {secret("Key")}
          <Row label="Goes into">
            <Select
              label="Goes into"
              value={a().query ? "query" : "header"}
              options={[
                { value: "header", label: "A header" },
                { value: "query", label: "The address" },
              ]}
              onChange={(v) =>
                edit((r) => {
                  r.auth.query = v === "query";
                })
              }
            />
          </Row>
        </Match>
      </Switch>
      <Show when={a().kind && a().kind !== "none"}>
        <p class="meta">A saved one lies in the keychain of this computer, not in a file.</p>
      </Show>
    </div>
  );
}

function BodyPart(props: { d: Draft }) {
  const b = () => props.d.req.body;
  const kind = () => b().kind || "none";
  const wrong = createMemo(() => (kind() === "json" ? notJson(b().text) : ""));
  const written = () => ["json", "xml", "text"].includes(kind());
  const put = (text: string) =>
    edit((r) => {
      r.body.text = text;
    });
  return (
    <div class="req-body">
      <div class="req-tools">
        <Select
          label="Body"
          value={kind()}
          options={BODY}
          onChange={(v) =>
            edit((r) => {
              r.body.kind = v;
              if (v !== "none" && r.method === "GET") r.method = "POST";
            })
          }
        />
        <span class="meta truncate grow" classList={{ "req-bad": !!wrong() }} title={wrong()}>
          {wrong() ? `Not JSON yet: ${wrong()}` : ""}
        </span>
        <Show when={kind() === "json" || kind() === "xml"}>
          <button
            type="button"
            class="btn ghost sm"
            disabled={!b().text || !!wrong()}
            onClick={() => put(kind() === "xml" ? prettyXml(b().text) : pretty(b().text))}
          >
            Beautify
          </button>
        </Show>
      </div>
      <Show when={written()}>
        <CodeBox
          label="Body"
          value={b().text}
          kind={kind() === "json" ? "json" : kind() === "xml" ? "xml" : "text"}
          onInput={put}
        />
      </Show>
      <Show when={kind() === "file"}>
        <Row label="File">
          <input
            class="input mono grow"
            spellcheck={false}
            value={b().text}
            placeholder="The whole path of the file"
            onInput={(e) => put(e.currentTarget.value)}
          />
        </Row>
      </Show>
      <Show when={kind() === "form" || kind() === "files"}>
        <div class="req-scroll">
          <Pairs
            what="Field"
            rows={b().fields}
            files={kind() === "files"}
            pasted={(t) =>
              /^[^=\s]+=[^\n]*$/.test(t.trim()) ? paramsOf(`?${t.trim()}`) : headersIn(t)
            }
            set={(rows) =>
              edit((r) => {
                r.body.fields = rows;
              })
            }
          />
        </div>
      </Show>
    </div>
  );
}

type Part = "params" | "headers" | "auth" | "body";
const [part, setPart] = createSignal<Part>("params");

export function RequestParts(props: { d: Draft }) {
  const r = () => props.d.req;
  const params = createMemo(() => [...paramsOf(r().url), ...r().off]);
  const names = createMemo(() => namesIn(r().url));
  const tabs = (): [Part, string][] => {
    const n = (label: string, count: number) => (count ? `${label} ${count}` : label);
    const auth = AUTH.find((a) => a.value === r().auth.kind);
    const body = BODY.find((b) => b.value === r().body.kind);
    return [
      ["params", n("Parameters", params().length + names().length)],
      ["headers", n("Headers", r().headers.filter((h) => h.on && h.name).length)],
      ["auth", auth && auth.value !== "none" ? auth.label : "Authorization"],
      ["body", body && body.value !== "none" ? `Body: ${body.label}` : "Body"],
    ];
  };
  const setParams = (rows: Pair[]) =>
    edit((q) => {
      q.url = withParams(
        q.url,
        rows.filter((p) => p.on),
      );
      q.off = rows.filter((p) => !p.on);
    });
  return (
    <>
      <div class="hier-head" role="tablist" aria-label="Parts of the request">
        <For each={tabs()}>
          {([id, label]) => (
            <button
              type="button"
              role="tab"
              class="find-toggle"
              classList={{ on: part() === id }}
              aria-selected={part() === id}
              onClick={() => setPart(id)}
            >
              {label}
            </button>
          )}
        </For>
      </div>
      <Switch>
        <Match when={part() === "params"}>
          <div class="req-scroll">
            <Show when={names().length}>
              <div class="meta">In the path</div>
              <div class="env-table req-pairs">
                <For each={names()}>
                  {(n) => (
                    <div class="env-row">
                      <span class="mono req-name">{n}</span>
                      <input
                        class="mono"
                        aria-label={`Value of ${n}`}
                        placeholder="Value"
                        spellcheck={false}
                        value={r().path[n] ?? ""}
                        onInput={(e) => {
                          const v = e.currentTarget.value;
                          edit((q) => {
                            q.path[n] = v;
                          });
                        }}
                      />
                    </div>
                  )}
                </For>
              </div>
              <div class="meta">After the question mark</div>
            </Show>
            <Pairs
              what="Parameter"
              rows={params()}
              set={setParams}
              pasted={(t) =>
                /^[^=\s]+=.*&/.test(t.trim()) ? paramsOf(`?${t.trim()}`) : headersIn(t)
              }
            />
          </div>
        </Match>
        <Match when={part() === "headers"}>
          <div class="req-scroll">
            <Pairs
              what="Header"
              rows={r().headers}
              pasted={headersIn}
              set={(rows) =>
                edit((q) => {
                  q.headers = rows;
                })
              }
            />
          </div>
        </Match>
        <Match when={part() === "auth"}>
          <Auth d={props.d} />
        </Match>
        <Match when={part() === "body"}>
          <BodyPart d={props.d} />
        </Match>
      </Switch>
    </>
  );
}
