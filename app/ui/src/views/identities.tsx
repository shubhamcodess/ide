/** Names in commits: which one an organisation uses, and the list of them. */
import { createSignal, For, Show } from "solid-js";
import { failed, type Org, text } from "../core/access";
import {
  type IdCheck,
  type Identity,
  type IdRule,
  idTick,
  newId,
  REST,
  setIdTick,
  sharedBy,
  useIdentity,
  whoText,
} from "../core/identity";
import { openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { call } from "../core/rpc";
import { Icon } from "../kit/icons";
import { Choice } from "./Choice";

const NEW = "+";
const MIXED = "?";
const repos = (n: number) => `${n} ${n === 1 ? "repository" : "repositories"}`;

export function CommitsAs(props: {
  /** Absent: for everything in no organisation. */
  org?: Org;
  identities: Identity[];
  rules: IdRule[];
  /** Folders of its repositories in the open folder. */
  roots: string[];
  onNew: (after: (id: string) => void) => void;
}) {
  const now = () =>
    props.org
      ? (sharedBy(props.org.owners, props.rules) ?? MIXED)
      : (props.rules.find((r) => r.scope === REST.scope && r.value === REST.value)?.identity ?? "");
  const choose = async (id: string) => {
    if (id === MIXED) return;
    if (id === NEW) {
      props.onNew((made) => void choose(made));
      return;
    }
    try {
      const r = await useIdentity(props.org ? props.org.owners : null, id, props.roots);
      const i = props.identities.find((x) => x.id === id);
      notify({
        kind: r.failed ? "error" : "success",
        text: !id
          ? "Repositories keep the name they have now."
          : `${repos(r.done)} here ${r.done === 1 ? "commits" : "commit"} from now on as ${i ? whoText(i) : "the new name"}.${
              r.failed ? ` ${repos(r.failed)} could not be changed.` : ""
            }`,
      });
    } catch (e) {
      failed(e);
    }
  };
  return (
    <div class="key-row slim">
      <span class="fg2 grow">Name in commits</span>
      <div class="key-pick">
        <Choice
          label={`Name in commits${props.org ? ` of ${props.org.name}` : ""}`}
          value={now()}
          options={[
            ...(now() === MIXED ? [{ value: MIXED, label: "Differs by owner" }] : []),
            { value: "", label: "As Git is set up" },
            ...props.identities.map((i) => ({ value: i.id, label: i.name, meta: i.email })),
            { value: NEW, label: "New name…" },
          ]}
          choose={(id) => void choose(id)}
        />
      </div>
    </div>
  );
}

const SIGNING = [
  { value: "", label: "Not signed" },
  { value: "ssh", label: "SSH key" },
  { value: "openpgp", label: "GPG key" },
  { value: "x509", label: "X.509 certificate" },
];

export function IdentityForm(props: {
  identity?: Identity;
  identities: Identity[];
  /** A repository whose name in commits is a good start. */
  root?: string;
  onDone: (id: string) => void;
  onCancel: () => void;
}) {
  const [name, setName] = createSignal(props.identity?.name ?? "");
  const [email, setEmail] = createSignal(props.identity?.email ?? "");
  const [format, setFormat] = createSignal<string>(props.identity?.signing_format ?? "");
  const [key, setKey] = createSignal(props.identity?.signing_key ?? "");
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  if (!props.identity && !props.identities.length && props.root)
    void call<IdCheck>("git.identity.resolve", { root: props.root })
      .then((r) => {
        if (name() || email()) return;
        setName(r.effective.name ?? "");
        // The list may have come in the meantime: an address in it is not offered twice.
        if (!props.identities.some((i) => i.email === r.effective.email))
          setEmail(r.effective.email ?? "");
      })
      .catch(() => {});
  const save = async () => {
    setBusy(true);
    setError("");
    const id =
      props.identity?.id ??
      newId(
        email(),
        props.identities.map((i) => i.id),
      );
    try {
      await call("git.identity.save", {
        ...props.identity,
        id,
        name: name().trim(),
        email: email().trim(),
        signing_format: format() || null,
        signing_key: format() ? key().trim() : null,
      });
      setIdTick(idTick() + 1);
      props.onDone(id);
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
          onInput={(e) => setName(e.currentTarget.value)}
        />
      </label>
      <label class="signin-row">
        <span class="fg2 signin-label">E-mail</span>
        <input
          class="input grow"
          value={email()}
          spellcheck={false}
          onInput={(e) => setEmail(e.currentTarget.value)}
        />
      </label>
      <div class="signin-row">
        <span class="fg2 signin-label">Signed with</span>
        <Choice label="Signed with" value={format()} options={SIGNING} choose={setFormat} />
        <Show when={format()}>
          <input
            class="input mono grow"
            aria-label="Key"
            value={key()}
            spellcheck={false}
            placeholder={format() === "ssh" ? "~/.ssh/id_ed25519.pub" : "Id of the key"}
            onInput={(e) => setKey(e.currentTarget.value)}
          />
        </Show>
      </div>
      <div class="signin-row">
        <button
          type="submit"
          class="btn primary"
          disabled={busy() || !name().trim() || !email().trim() || (!!format() && !key().trim())}
        >
          Save
        </button>
        <button type="button" class="btn ghost" onClick={() => props.onCancel()}>
          Cancel
        </button>
        <span class="signin-error grow truncate" role="status">
          {error()}
        </span>
      </div>
    </form>
  );
}

export function IdentityList(props: {
  identities: Identity[];
  rules: IdRule[];
  onEdit: (i?: Identity) => void;
}) {
  const uses = (i: Identity) => props.rules.filter((r) => r.identity === i.id);
  const usedBy = (i: Identity) =>
    uses(i)
      .map((r) => (r.value === "*" ? "everything else" : r.value))
      .join(", ");
  const remove = async (i: Identity) => {
    try {
      for (const r of uses(i)) await call("git.rule.remove", { scope: r.scope, value: r.value });
      await call("git.identity.remove", { id: i.id });
      setIdTick(idTick() + 1);
      notify({
        kind: "success",
        text: `${i.name} is removed. Repositories that had it keep it until you choose another.`,
      });
    } catch (e) {
      failed(e);
    }
  };
  return (
    <section>
      <div class="keys-org">
        <h3 class="grow">Names in commits</h3>
        <button type="button" class="btn sm" onClick={() => props.onEdit()}>
          Add a name…
        </button>
      </div>
      <For
        each={props.identities}
        fallback={
          <div class="prefs-empty">
            None yet: commits carry the name Git is set up with. Add one to use another name and
            address for a company.
          </div>
        }
      >
        {(i) => (
          <div class="key-row">
            <div class="key-main">
              <div class="key-line">
                <span class="strong truncate">{i.name}</span>
                <span class="fg2 truncate">{i.email}</span>
                <Show when={i.signing_format}>
                  <span class="meta">signed</span>
                </Show>
              </div>
              <Show when={usedBy(i)}>
                <div class="meta truncate">Used for {usedBy(i)}</div>
              </Show>
            </div>
            <button
              type="button"
              class="fbox-btn"
              aria-label={`Actions for ${i.name}, ${i.email}`}
              title="Actions"
              onClick={(e) => {
                const box = e.currentTarget.getBoundingClientRect();
                openContextMenu(box.left, box.bottom + 2, [
                  { label: "Edit…", run: () => props.onEdit(i) },
                  "-",
                  { label: "Remove", danger: true, run: () => void remove(i) },
                ]);
              }}
            >
              <Icon name="more" size={14} />
            </button>
          </div>
        )}
      </For>
    </section>
  );
}
