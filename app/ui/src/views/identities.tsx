/** Git identities: which one an organisation uses, and the list of them. */
import { createSignal, For, Show } from "solid-js";
import { failed, type Org, text } from "../core/access";
import {
  type IdCheck,
  type Identity,
  type IdRule,
  identityOptions,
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
export const MIXED = "?";
const repos = (n: number) => `${n} ${n === 1 ? "repository" : "repositories"}`;

/** What an organisation has now: an id, "" for none, or MIXED. */
export const identityOf = (org: Org | undefined, rules: IdRule[]) =>
  org
    ? (sharedBy(org.owners, rules) ?? MIXED)
    : (rules.find((r) => r.scope === REST.scope && r.value === REST.value)?.identity ?? "");

/** Gives owners an identity and says what came of it. */
export async function giveIdentity(
  owners: string[] | null,
  id: string,
  roots: string[],
  all: Identity[],
) {
  try {
    const r = await useIdentity(owners, id, roots);
    const i = all.find((x) => x.id === id);
    const as = i ? whoText(i) : "the new identity";
    notify({
      kind: r.failed ? "error" : "success",
      text: !id
        ? "Repositories keep the identity they have now."
        : [
            r.done
              ? `${repos(r.done)} here ${r.done === 1 ? "commits" : "commit"} from now on as ${as}.`
              : `Its repositories commit as ${as} once they are opened here.`,
            r.kept
              ? `${repos(r.kept)} with an identity of ${r.kept === 1 ? "its" : "their"} own kept it.`
              : "",
            r.failed ? `${repos(r.failed)} could not be changed.` : "",
          ]
            .filter(Boolean)
            .join(" "),
    });
  } catch (e) {
    failed(e);
  }
}

export function CommitsAs(props: {
  /** Absent: for everything in no organisation. */
  org?: Org;
  identities: Identity[];
  rules: IdRule[];
  /** Folders of its repositories in the open folder. */
  roots: string[];
  onNew: (after: (id: string) => void) => void;
}) {
  const now = () => identityOf(props.org, props.rules);
  const choose = async (id: string) => {
    if (id === MIXED) return;
    if (id === NEW) return props.onNew((made) => void choose(made));
    await giveIdentity(props.org ? props.org.owners : null, id, props.roots, props.identities);
  };
  return (
    <div class="acc-pick" title="The Git identity its commits get">
      <Choice
        label={`Git identity of ${props.org ? props.org.name : "everything else"}`}
        value={now()}
        options={[
          ...(now() === MIXED ? [{ value: MIXED, label: "Differs by owner" }] : []),
          { value: "", label: "As Git is set up" },
          ...identityOptions(props.identities),
          { value: NEW, label: "New identity…" },
        ]}
        choose={(id) => void choose(id)}
      />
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
  orgs: Org[];
  onEdit: (i?: Identity) => void;
}) {
  const uses = (i: Identity) => props.rules.filter((r) => r.identity === i.id);
  /** The organisations that have it, then what else names it. */
  const usedBy = (i: Identity) => {
    const all = uses(i);
    const mine = props.orgs.filter(
      (o) => o.owners.length && sharedBy(o.owners, props.rules) === i.id,
    );
    const said = (v: string) => mine.some((o) => o.owners.includes(v.toLowerCase()));
    return [
      ...mine.map((o) => o.name),
      ...all
        .filter((r) => !said(r.value))
        .map((r) => (r.value === "*" ? "everything else" : r.value)),
    ].join(", ");
  };
  const remove = async (i: Identity) => {
    try {
      for (const r of uses(i)) await call("git.rule.remove", { scope: r.scope, value: r.value });
      await call("git.identity.remove", { id: i.id });
      setIdTick(idTick() + 1);
      notify({
        kind: "success",
        text: `${i.email} is removed. Repositories that had it keep it until you choose another.`,
      });
    } catch (e) {
      failed(e);
    }
  };
  return (
    <For
      each={props.identities}
      fallback={
        <div class="acc-none">
          None yet: commits carry the name Git is set up with. Add one to use another name and
          e-mail for a company.
        </div>
      }
    >
      {(i) => (
        <div class="tools-row acc-line">
          <Icon name="user" size={15} class="fg3" />
          <div class="acc-main">
            <div class="truncate">{i.email}</div>
            <div class="meta truncate">
              {i.name}
              {i.signing_format ? " · signed" : ""}
              {usedBy(i) ? ` · for ${usedBy(i)}` : " · no organisation uses it yet"}
            </div>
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
  );
}
