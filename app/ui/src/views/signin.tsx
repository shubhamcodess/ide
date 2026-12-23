/**
 * Adding a key: GitHub's own sign-in in a terminal, an access token, an SSH key
 * or a GitHub App. The key goes straight to the system keychain.
 */
import { createSignal, For, onCleanup, Show } from "solid-js";
import {
  type Found,
  failed,
  isRefusal,
  type Key,
  type KeyKind,
  keysChanged,
  type Refusal,
  runInTerminal,
  text,
} from "../core/access";
import { copyToClipboard, openWeb } from "../core/os";
import { createRead } from "../core/read";
import { call } from "../core/rpc";

type Way = "gh" | "token" | "ssh" | "app";
interface Added {
  key: Key;
  renewed: boolean;
}
type Reply = Added | Refusal | { choose_installation: { id: number; account: string }[] };

const cleanServer = (s: string) =>
  s
    .trim()
    .toLowerCase()
    .replace(/^https?:\/\//, "")
    .replace(/\/.*$/, "") || "github.com";
/** The rights a classic token is asked for: repositories, organisations, workflows, gists. */
const RIGHTS = "repo,read:org,workflow,gist";

export function SignIn(props: {
  server?: string;
  org?: string;
  /** Replaces this key; everything that uses it goes on. */
  renew?: Key;
  /** Reading repositories needs a key that answers for GitHub, so no SSH there. */
  noSsh?: boolean;
  onDone: (key: Key) => void | Promise<void>;
  onCancel?: () => void;
}) {
  const kind = props.renew?.kind;
  const [way, setWay] = createSignal<Way>(kind ?? "gh");
  const [server, setServer] = createSignal(props.renew?.server ?? props.server ?? "github.com");
  const [busy, setBusy] = createSignal("");
  const [error, setError] = createSignal("");
  const [choice, setChoice] = createSignal<{ id: number; account: string }[]>([]);
  const [found, { refetch }] = createRead(() => call<Found>("access.found", {}, 30_000));
  let secret: HTMLInputElement | undefined;
  let app: HTMLInputElement | undefined;
  let file: HTMLInputElement | undefined;
  let gone = false;
  let waiting = 0;
  onCleanup(() => {
    gone = true;
  });

  const add = (more: Record<string, unknown>) =>
    call<Reply>(
      "access.key.add",
      {
        server: cleanServer(server()),
        ...(props.org ? { org: props.org } : {}),
        ...(props.renew ? { id: props.renew.id } : {}),
        ...more,
      },
      // macOS may ask for the keychain first, and a person answers that.
      300_000,
    );
  const take = async (r: Reply) => {
    if ("choose_installation" in r) {
      setChoice(r.choose_installation);
      return;
    }
    if (isRefusal(r)) throw new Error(r.message);
    keysChanged();
    setBusy("Reading your repositories…");
    await props.onDone(r.key);
  };
  const finish = async (more: Record<string, unknown>) => {
    setError("");
    setChoice([]);
    setBusy("Checking the key…");
    try {
      await take(await add(more));
    } catch (e) {
      setError(text(e));
    } finally {
      setBusy("");
    }
  };

  const command = () =>
    `gh auth login --hostname ${cleanServer(server())} --web --git-protocol https --scopes workflow`;
  /** GitHub's page and code are gh's work; here we only watch for the account. */
  const withGitHub = async () => {
    setError("");
    const host = cleanServer(server());
    if (!/^[a-z0-9.:-]+$/.test(host) || host.startsWith("-")) {
      setError("This is not a server name.");
      return;
    }
    const look = () => call<Found>("access.found", {}, 30_000);
    let before: Found;
    try {
      before = await look();
    } catch (e) {
      setError(text(e));
      return;
    }
    const known = new Set(before.accounts.filter((a) => a.server === host).map((a) => a.login));
    if (!runInTerminal("Sign in", before.home ?? undefined, command())) {
      await copyToClipboard(command()).catch(() => {});
      setError("Copied the command. Run it in a terminal; the account is noticed here.");
    }
    const mine = ++waiting;
    setBusy("Finish the sign-in in the terminal and your browser…");
    // Fifteen minutes, as long as GitHub's code is good for.
    for (let i = 0; i < 450 && !gone && mine === waiting; i++) {
      await new Promise((r) => setTimeout(r, 2000));
      const now = await look().catch(() => null);
      if (gone || mine !== waiting) return;
      const there = now?.accounts.filter((a) => a.server === host) ?? [];
      // Signing in again to an account that was there writes the list again.
      const done =
        there.find((a) => !known.has(a.login)) ??
        (now && now.changed > before.changed ? there.find((a) => a.active) : undefined);
      if (done) return void finish({ kind: "gh", login: done.login });
    }
    if (!gone && mine === waiting) setBusy("");
  };
  const stopWaiting = () => {
    waiting++;
    setBusy("");
    void refetch();
  };
  const fromToken = () => {
    const token = secret?.value.trim();
    if (!token) return;
    if (secret) secret.value = "";
    void finish({ kind: "token", token });
  };
  const fromApp = (installation?: number) =>
    void finish({
      kind: "app",
      app_id: app?.value.trim(),
      pem_file: file?.value.trim(),
      ...(installation ? { installation } : {}),
    });
  const page = () =>
    `https://${cleanServer(server())}/settings/tokens/new?scopes=${encodeURIComponent(RIGHTS)}`;

  const ways = (): [Way, string][] => {
    if (kind) return kind === "ssh" || kind === "app" ? [[kind, ""]] : GITHUB;
    return props.noSsh
      ? [...GITHUB, ["app", "GitHub App"]]
      : [...GITHUB, ["ssh", "SSH key"], ["app", "GitHub App"]];
  };
  const accounts = () =>
    (found.latest?.accounts ?? []).filter(
      (a) =>
        a.server === cleanServer(server()) &&
        (props.renew ? a.login === props.renew.login : !a.added),
    );
  const sshKeys = () => (found.latest?.ssh ?? []).filter((k) => !k.added);

  return (
    <div class="signin">
      <Show when={ways().length > 1}>
        <div class="segmented">
          <For each={ways()}>
            {([id, label]) => (
              <button
                type="button"
                class="btn sm"
                aria-pressed={way() === id}
                classList={{ on: way() === id }}
                disabled={!!busy()}
                onClick={() => {
                  setError("");
                  setWay(id);
                }}
              >
                {label}
              </button>
            )}
          </For>
        </div>
      </Show>
      <label class="signin-row">
        <span class="fg2 signin-label">Server</span>
        <input
          class="input grow"
          value={server()}
          disabled={!!props.renew}
          spellcheck={false}
          onInput={(e) => setServer(e.currentTarget.value)}
        />
      </label>

      <Show when={way() === "gh"}>
        <Show
          when={found.latest?.cli !== false}
          fallback={
            <p class="fg2">
              The GitHub CLI (gh) is not installed on this computer. Install it, or use an access
              token.
            </p>
          }
        >
          <div class="signin-row wrap">
            <For each={accounts()}>
              {(a) => (
                <button
                  type="button"
                  class="btn"
                  disabled={!!busy()}
                  onClick={() => void finish({ kind: "gh", login: a.login })}
                >
                  Use {a.login}
                </button>
              )}
            </For>
            <button
              type="button"
              class="btn primary"
              disabled={!!busy()}
              onClick={() => void withGitHub()}
            >
              {accounts().length ? "Sign in with another account" : "Sign in with GitHub"}
            </button>
          </div>
          <p class="meta">
            Opens a terminal with GitHub's own sign-in, which shows a code for your browser.
          </p>
        </Show>
      </Show>

      <Show when={way() === "token"}>
        <form
          class="signin-row"
          onSubmit={(e) => {
            e.preventDefault();
            fromToken();
          }}
        >
          <span class="fg2 signin-label">Token</span>
          <input
            ref={secret}
            class="input grow"
            type="password"
            autocomplete="off"
            aria-label="Access token"
          />
          <button type="submit" class="btn primary" disabled={!!busy()}>
            Connect
          </button>
        </form>
        <p class="meta">
          Rights it needs: repo, read:org, workflow, gist.{" "}
          <button
            type="button"
            class="log-ref"
            onClick={() => void openWeb(page()).catch((e) => failed(e))}
          >
            Create one on GitHub
          </button>
        </p>
      </Show>

      <Show when={way() === "ssh"}>
        <For each={sshKeys()}>
          {(k) => (
            <div class="signin-row">
              <span class="mono truncate grow" title={k.path}>
                {k.path}
              </span>
              <span class="meta truncate">{k.hosts.join(", ")}</span>
              <button
                type="button"
                class="btn sm"
                disabled={!!busy()}
                onClick={() => void finish({ kind: "ssh", path: k.path })}
              >
                Add
              </button>
            </div>
          )}
        </For>
        <form
          class="signin-row"
          onSubmit={(e) => {
            e.preventDefault();
            if (file?.value.trim()) void finish({ kind: "ssh", path: file.value.trim() });
          }}
        >
          <span class="fg2 signin-label">Key file</span>
          <input
            ref={file}
            class="input mono grow"
            placeholder="Full path of the private key"
            spellcheck={false}
          />
          <button type="submit" class="btn" disabled={!!busy()}>
            Add
          </button>
        </form>
        <p class="meta">Only the path is kept. The key itself is never read or copied.</p>
      </Show>

      <Show when={way() === "app"}>
        <form
          class="signin-form"
          onSubmit={(e) => {
            e.preventDefault();
            if (app?.value.trim() && file?.value.trim()) fromApp();
          }}
        >
          <label class="signin-row">
            <span class="fg2 signin-label">App ID</span>
            <input ref={app} class="input mono grow" inputmode="numeric" />
          </label>
          <label class="signin-row">
            <span class="fg2 signin-label">Private key</span>
            <input
              ref={file}
              class="input mono grow"
              placeholder="Full path of the .pem file"
              spellcheck={false}
            />
          </label>
          <button type="submit" class="btn primary" disabled={!!busy()}>
            Connect
          </button>
        </form>
        <Show when={choice().length}>
          <p class="fg2">This App is installed in several places. Which one?</p>
          <div class="signin-row wrap">
            <For each={choice()}>
              {(c) => (
                <button type="button" class="btn sm" onClick={() => fromApp(c.id)}>
                  {c.account}
                </button>
              )}
            </For>
          </div>
        </Show>
        <p class="meta">
          The file is read once and its key kept in the system keychain. Work done with it is shown
          under the App's name.
        </p>
      </Show>

      <div class="signin-row" role="status">
        <Show
          when={busy()}
          fallback={<span class={error() ? "signin-error" : "meta"}>{error()}</span>}
        >
          <span class="busy-ring" aria-hidden="true" /> <span class="fg2">{busy()}</span>
          <Show when={busy().startsWith("Finish")}>
            <button type="button" class="btn ghost sm" onClick={stopWaiting}>
              Stop waiting
            </button>
          </Show>
        </Show>
        <span class="grow" />
        <Show when={props.onCancel && !busy()}>
          <button type="button" class="btn ghost sm" onClick={() => props.onCancel?.()}>
            Cancel
          </button>
        </Show>
      </div>
    </div>
  );
}

const GITHUB: [Way, string][] = [
  ["gh", "GitHub sign-in"],
  ["token", "Access token"],
];
/** Kinds that may take the place of each other. */
export const sameWay = (a: KeyKind, b: KeyKind) => (a === "ssh") === (b === "ssh");
