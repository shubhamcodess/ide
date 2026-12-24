/** An organisation: its name, the repositories that are its own, and the accounts that open them. */
import { createSignal, For, Show } from "solid-js";
import { type Key, KINDS, nameOf, type Org, text } from "../core/access";
import { call } from "../core/rpc";

export interface Source {
  /** `server/owner`, in lower case. */
  id: string;
  owner: string;
  server: string;
  repos: number;
}

export function OrgForm(props: {
  /** Absent: a new one. */
  org?: Org;
  orgs: Org[];
  keys: Key[];
  sources: Source[];
  onDone: (name: string, owners: string[]) => void;
  onCancel: () => void;
  onRemove?: () => void;
}) {
  const [name, setName] = createSignal(props.org?.name ?? "");
  const [owners, setOwners] = createSignal<string[]>(props.org?.owners ?? []);
  const [keys, setKeys] = createSignal<string[]>(
    props.org ? props.keys.filter((k) => k.org === props.org?.id).map((k) => k.id) : [],
  );
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const flip = (list: string[], id: string) =>
    list.includes(id) ? list.filter((x) => x !== id) : [...list, id];
  /** Those of this workspace, and what it has from others. */
  const sources = (): Source[] => [
    ...props.sources,
    ...(props.org?.owners ?? [])
      .filter((id) => !props.sources.some((s) => s.id === id))
      .map((id) => {
        const [server = "", owner = ""] = id.split("/");
        return { id, server, owner, repos: 0 };
      }),
  ];
  const elsewhere = (in_: (o: Org) => boolean) => {
    const o = props.orgs.find((o) => o.id !== "default" && o.id !== props.org?.id && in_(o));
    return o ? `now in ${o.name}` : "";
  };
  const save = async () => {
    setBusy(true);
    setError("");
    try {
      await call("access.org.save", {
        ...(props.org ? { id: props.org.id } : {}),
        name: name().trim(),
        owners: owners(),
        keys: keys(),
      });
      props.onDone(name().trim(), owners());
    } catch (e) {
      setError(text(e));
      setBusy(false);
    }
  };
  let field: HTMLInputElement | undefined;
  queueMicrotask(() => field?.focus());

  return (
    <form
      class="org-form"
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
    >
      <label class="signin-row">
        <span class="fg2 signin-label">Name</span>
        <input
          ref={field}
          class="input grow"
          value={name()}
          placeholder="For example the name of a company"
          onInput={(e) => setName(e.currentTarget.value)}
        />
      </label>
      <fieldset>
        <legend>Its repositories</legend>
        <For
          each={sources()}
          fallback={<p class="meta">The open folder has none with a server.</p>}
        >
          {(s) => (
            <label class="org-pick">
              <input
                type="checkbox"
                checked={owners().includes(s.id)}
                onChange={() => setOwners(flip(owners(), s.id))}
              />
              <span class="truncate">{s.owner}</span>
              <span class="meta">
                {s.server}
                {s.repos ? ` · ${s.repos} here` : " · none in the open folder"}
              </span>
              <span class="meta">{elsewhere((o) => o.owners.includes(s.id))}</span>
            </label>
          )}
        </For>
      </fieldset>
      <fieldset>
        <legend>Accounts that open them</legend>
        <For each={props.keys} fallback={<p class="meta">None yet. Add one after saving.</p>}>
          {(k) => (
            <label class="org-pick">
              <input
                type="checkbox"
                checked={keys().includes(k.id)}
                onChange={() => setKeys(flip(keys(), k.id))}
              />
              <span class="truncate">{nameOf(k)}</span>
              <span class="meta">
                {KINDS[k.kind]} · {k.server}
              </span>
              <span class="meta">{elsewhere((o) => o.id === k.org)}</span>
            </label>
          )}
        </For>
      </fieldset>
      <div class="signin-row">
        <button type="submit" class="btn primary" disabled={busy() || !name().trim()}>
          {props.org ? "Save" : "Create"}
        </button>
        <button type="button" class="btn ghost" onClick={() => props.onCancel()}>
          Cancel
        </button>
        <span class="signin-error grow truncate" role="status">
          {error()}
        </span>
        <Show when={props.onRemove}>
          <button type="button" class="btn ghost" onClick={() => props.onRemove?.()}>
            Remove organisation
          </button>
        </Show>
      </div>
    </form>
  );
}
