/** Connecting GitHub: the GitHub CLI's sign-in, or a token; kept in the system keychain. */
import { createSignal, Show } from "solid-js";
import { call } from "../core/rpc";

export function SignIn(props: { cli: boolean; onDone: () => void }) {
  const [host, setHost] = createSignal("github.com");
  const [busy, setBusy] = createSignal("");
  const [error, setError] = createSignal("");
  let token: HTMLInputElement | undefined;

  const finish = async (add: () => Promise<{ id: string }>) => {
    setError("");
    setBusy("Signing in…");
    try {
      const src = await add();
      setBusy("Reading your repositories…");
      await call("catalog.sync", { source: src.id }, 180_000);
      props.onDone();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy("");
    }
  };
  const clean = () =>
    host()
      .trim()
      .replace(/^https?:\/\//, "")
      .replace(/\/.*$/, "") || "github.com";
  const fromCli = () => finish(() => call("catalog.source.from_cli", { host: clean() }, 30_000));
  const fromToken = () => {
    const value = token?.value.trim();
    if (!value) return;
    if (token) token.value = "";
    void finish(() =>
      call("catalog.source.add", {
        id: clean().replace(/[.:]/g, "-"),
        token: value,
        ...(clean() === "github.com" ? {} : { api_base: `https://${clean()}/api/v3` }),
      }),
    );
  };

  return (
    <div class="signin">
      <label class="signin-row">
        <span class="fg3">Server</span>
        <input
          class="input grow"
          value={host()}
          spellcheck={false}
          onInput={(e) => setHost(e.currentTarget.value)}
        />
      </label>
      <Show when={props.cli}>
        <button
          type="button"
          class="btn primary"
          disabled={!!busy()}
          onClick={() => void fromCli()}
        >
          Use my GitHub CLI sign-in
        </button>
      </Show>
      <form
        class="signin-row"
        onSubmit={(e) => {
          e.preventDefault();
          fromToken();
        }}
      >
        <input
          ref={token}
          class="input grow"
          type="password"
          autocomplete="off"
          aria-label="Access token"
          placeholder={
            props.cli ? "Or paste an access token (repo scope)" : "Access token (repo scope)"
          }
        />
        <button type="submit" class="btn" disabled={!!busy()}>
          Connect
        </button>
      </form>
      <div class="meta" role="status">
        <Show when={busy()} fallback={error() || "Kept in your system keychain, never in a file."}>
          <span class="busy-ring" aria-hidden="true" /> {busy()}
        </Show>
      </div>
    </div>
  );
}
