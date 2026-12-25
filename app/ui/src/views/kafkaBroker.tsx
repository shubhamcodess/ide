/** One broker on this computer: a Kafka the person has or chooses to download, started and stopped here. */
import { createSignal, onCleanup, onMount, Show } from "solid-js";
import { choose, message, refreshClusters, setTab } from "../core/kafka";
import { openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { inShell, pickFolder } from "../core/os";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import { withWork } from "../editor/state";
import { Icon } from "../kit/icons";

interface Download {
  version: string;
  url: string;
  sha256?: string;
  sha512?: string;
}
interface Status {
  running: boolean;
  bootstrap: string | null;
  started_ms: number | null;
  output: string[];
  usable: boolean;
  /** Why it is not. */
  missing: string | null;
  found: string | null;
  chosen_home: string | null;
  download: Download | null;
}
const LOOK_MS = 4000;
/** Where Apache keeps every version; what is typed there can be changed. */
const official = (v: string) => `https://archive.apache.org/dist/kafka/${v}/kafka_2.13-${v}.tgz`;

export function LocalBroker() {
  let box: HTMLElement | undefined;
  const [status, { refetch }] = createRead(
    () => "status",
    () => call<Status>("kafka.broker.status", { lines: 200 }),
  );
  const [busy, setBusy] = createSignal("");
  const [setup, setSetup] = createSignal(false);
  const [output, setOutput] = createSignal(false);
  onMount(() => {
    const t = setInterval(() => {
      if (box?.offsetParent && document.visibilityState === "visible" && !busy()) void refetch();
    }, LOOK_MS);
    onCleanup(() => clearInterval(t));
  });
  const act = async (word: string, work: () => Promise<unknown>) => {
    setBusy(word);
    try {
      await work();
    } catch (e) {
      notify({ kind: "error", text: message(e).replace(/`/g, "") });
    } finally {
      await refetch();
      setBusy("");
    }
  };
  const start = (fresh = false) =>
    act("Starting…", async () => {
      await call("kafka.broker.start", { fresh }, 180_000);
      await refreshClusters();
      choose("local");
      setTab("clusters");
    });
  const stop = () => act("Stopping…", () => call("kafka.broker.stop", {}, 40_000));
  const how = () => {
    const s = status();
    if (busy()) return busy();
    if (!s) return "";
    if (s.running) return `runs on ${s.bootstrap}`;
    return s.usable ? "is not running" : "is not set up";
  };
  return (
    <section class="kafka-broker" ref={box}>
      <h3 class="section-label">Broker on this computer</h3>
      <div class="row box-row kafka-plain">
        <span class="run-dot" classList={{ live: status()?.running && !busy(), wait: !!busy() }} />
        <span class="kafka-name truncate">local</span>
        <span class="meta truncate grow" title={status()?.found ?? undefined}>
          {how()}
        </span>
        <Show when={status()?.output.length}>
          <button
            type="button"
            class="btn ghost sm"
            aria-expanded={output()}
            onClick={() => setOutput(!output())}
          >
            {output() ? "Hide the output" : "Output"}
          </button>
        </Show>
        <Show when={status()?.usable && !status()?.running}>
          <button type="button" class="btn sm" disabled={!!busy()} onClick={() => void start()}>
            Start
          </button>
        </Show>
        <Show when={status()?.running}>
          <button type="button" class="btn sm" disabled={!!busy()} onClick={() => void stop()}>
            Stop
          </button>
        </Show>
        <Show when={status() && !status()?.usable && !setup()}>
          <button type="button" class="btn sm" onClick={() => setSetup(true)}>
            Set up…
          </button>
        </Show>
        <Show when={status()?.usable}>
          <button
            type="button"
            class="icon-btn"
            title="More for the broker"
            aria-label="More for the broker"
            onClick={(e) => {
              const r = e.currentTarget.getBoundingClientRect();
              openContextMenu(
                r.left,
                r.bottom + 3,
                [
                  { label: "Use another Kafka…", run: () => setSetup(true) },
                  {
                    label: "Start empty, without its old topics",
                    danger: true,
                    disabled: status()?.running,
                    reason: "Stop it first",
                    run: () => void start(true),
                  },
                ],
                { back: e.currentTarget },
              );
            }}
          >
            <Icon name="more" size={14} />
          </button>
        </Show>
      </div>
      <Show when={output() && status()?.output.length}>
        <pre class="kafka-output mono selectable">{status()?.output.join("\n")}</pre>
      </Show>
      <Show when={setup()}>
        <Setup
          now={status() ?? undefined}
          done={() => {
            setSetup(false);
            void refetch();
          }}
        />
      </Show>
    </section>
  );
}

function Setup(props: { now?: Status; done: () => void }) {
  const [own, setOwn] = createSignal(!props.now?.download || !!props.now.chosen_home);
  const [home, setHome] = createSignal(props.now?.chosen_home ?? "");
  const [version, setVersion] = createSignal(props.now?.download?.version ?? "");
  const [url, setUrl] = createSignal(props.now?.download?.url ?? "");
  const [sum, setSum] = createSignal(
    props.now?.download?.sha512 ?? props.now?.download?.sha256 ?? "",
  );
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const save = async () => {
    setError("");
    setBusy(true);
    try {
      if (own()) {
        await call("settings.set", { key: "kafka.broker.home", value: home().trim() });
        const s = await call<Status>("kafka.broker.status", { lines: 1 });
        if (!s.usable) throw new Error((s.missing ?? "").replace(/`/g, ""));
      } else {
        await call("settings.set", {
          key: "kafka.broker.download",
          value: { version: version().trim(), url: url().trim(), sha512: sum().trim() },
        });
        await call("settings.set", { key: "kafka.broker.home", value: null });
        await withWork(
          `Downloading Kafka ${version().trim()}`,
          call("kafka.broker.install", {}, 1_800_000),
        );
      }
      props.done();
    } catch (e) {
      setError(message(e));
    } finally {
      setBusy(false);
    }
  };
  const full = () => (own() ? home().trim() : version().trim() && url().trim() && sum().trim());
  const Line = (p: {
    label: string;
    value: string;
    set: (v: string) => void;
    place?: string;
    hint?: string;
  }) => (
    <div class="signin-row">
      <span class="fg2 signin-label">{p.label}</span>
      <div class="grow">
        <input
          class="input mono"
          aria-label={p.label}
          value={p.value}
          placeholder={p.place}
          spellcheck={false}
          onInput={(e) => p.set(e.currentTarget.value)}
        />
        <Show when={p.hint}>
          <p class="meta">{p.hint}</p>
        </Show>
      </div>
    </div>
  );
  return (
    <form
      class="run-form kafka-setup"
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
    >
      <fieldset class="segmented" aria-label="Where Kafka comes from">
        <button
          type="button"
          class="btn sm"
          classList={{ on: own() }}
          aria-pressed={own()}
          onClick={() => setOwn(true)}
        >
          A Kafka I have
        </button>
        <button
          type="button"
          class="btn sm"
          classList={{ on: !own() }}
          aria-pressed={!own()}
          onClick={() => setOwn(false)}
        >
          Download one
        </button>
      </fieldset>
      <Show
        when={own()}
        fallback={
          <>
            <Line
              label="Version"
              value={version()}
              place="3.9.1"
              set={(v) => {
                if (!url() || url() === official(version()))
                  setUrl(v.trim() ? official(v.trim()) : "");
                setVersion(v);
              }}
            />
            <Line label="Address" value={url()} set={setUrl} place={official("3.9.1")} />
            <Line
              label="Checksum"
              value={sum()}
              set={setSum}
              place="SHA-512 or SHA-256"
              hint="Apache has it at the same address with .sha512 at the end. The file is refused when it is not the same."
            />
          </>
        }
      >
        <Line
          label="Folder"
          value={home()}
          set={setHome}
          place="/opt/kafka_2.13-3.9.1"
          hint="The unpacked folder with bin and libs in it. It needs Java 17 or newer."
        />
      </Show>
      <Show when={error()}>
        <p class="bad selectable" role="alert">
          {error()}
        </p>
      </Show>
      <div class="kafka-line">
        <button type="submit" class="btn primary" disabled={busy() || !full()}>
          {own() ? "Use it" : busy() ? "Downloading…" : "Download it"}
        </button>
        <Show when={own() && inShell()}>
          <button
            type="button"
            class="btn"
            onClick={() => void pickFolder().then((f) => f && setHome(f))}
          >
            Choose…
          </button>
        </Show>
        <button type="button" class="btn ghost" disabled={busy()} onClick={() => props.done()}>
          Cancel
        </button>
      </div>
    </form>
  );
}
