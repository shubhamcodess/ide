/**
 * A new Spring Boot application, written here from a few choices: no website is
 * asked. Versions come from this computer; Maven Central is asked by a click.
 */
import { createMemo, createSignal, For, Show } from "solid-js";
import { closeView } from "../core/layout";
import { notify } from "../core/notify";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import type { Versions } from "../editor/addLibrary";
import { goTo } from "../editor/goto";
import { Choice } from "./Choice";
import type { ViewProps } from "./registry";

/** What is offered first; anything else is added with "Add a Spring starter". */
const PARTS: [string, string][] = [
  ["web", "Web: controllers and REST"],
  ["validation", "Validation of what comes in"],
  ["data-jpa", "Database with JPA"],
  ["postgresql", "PostgreSQL driver"],
  ["h2", "H2, a database in memory"],
  ["kafka", "Kafka listeners and senders"],
  ["security", "Security: sign-in and roles"],
  ["actuator", "Actuator: health and metrics"],
  ["webflux", "WebFlux: reactive web and WebClient"],
  ["data-redis", "Redis"],
  ["lombok", "Lombok"],
];
const say = (e: unknown) => (e instanceof Error ? e.message : String(e));
/** A name as a folder and an artifact have it: `Order service` → `order-service`. */
export const slug = (s: string) =>
  s
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "");

export function SpringNew(props: ViewProps) {
  const [name, setName] = createSignal("");
  const [group, setGroup] = createSignal("com.example");
  const [kotlin, setKotlin] = createSignal(false);
  const [gradle, setGradle] = createSignal(false);
  const [java, setJava] = createSignal("21");
  const [boot, setBoot] = createSignal("");
  const [parts, setParts] = createSignal<string[]>(["web"]);
  const [online, setOnline] = createSignal(false);
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const root = () => props.ws.root ?? "";

  const versions = (group: string, artifact: string) => async (on: { online: boolean }) =>
    (await call<Versions>("build.versions", { group, artifact, ...on }, 60_000)).versions
      .filter((v) => v.finished)
      .map((v) => v.version);
  const [boots] = createRead(
    () => ({ online: online() }),
    versions("org.springframework.boot", "spring-boot"),
  );
  const [kotlins] = createRead(
    () => (kotlin() ? { online: online() } : null),
    versions("org.jetbrains.kotlin", "kotlin-stdlib"),
  );
  const bootNow = () => boot() || boots()?.[0] || "";
  const dir = () => slug(name());
  const ready = createMemo(
    () => !!dir() && !!group().trim() && !!bootNow() && (!kotlin() || !!kotlins()?.[0]) && !busy(),
  );

  const create = async () => {
    setBusy(true);
    setError("");
    const made: string[] = [];
    try {
      const { files } = await call<{ files: { path: string; text: string }[] }>("spring.start", {
        name: name().trim(),
        group: group().trim(),
        artifact: dir(),
        java: Number(java()),
        kotlin: kotlin(),
        kotlin_version: kotlins()?.[0] ?? "",
        gradle: gradle(),
        boot: bootNow(),
        starters: parts().filter((p) => p !== "lombok" || !kotlin()),
      });
      const there = await call("file.info", { root: root(), path: dir() }).catch(() => null);
      if (there) throw new Error(`A folder ${dir()} is there already.`);
      for (const f of files) {
        const path = `${dir()}/${f.path}`;
        await call("file.create", { root: root(), path, text: f.text });
        made.push(path);
      }
      notify({ kind: "success", text: `${dir()} was made, with ${files.length} files.` });
      closeView(props.view.id);
      const main = made.find((p) => /Application\.(java|kt)$/.test(p)) ?? made[0];
      if (main) goTo(root(), main, 1);
    } catch (e) {
      setError(made.length ? `${say(e)} ${made.length} files were made before that.` : say(e));
      setBusy(false);
    }
  };
  const flip = (id: string) =>
    setParts((l) => (l.includes(id) ? l.filter((x) => x !== id) : [...l, id]));
  const Two = (p: {
    label: string;
    of: [string, string];
    on: boolean;
    set: (v: boolean) => void;
  }) => (
    <div class="signin-row">
      <span class="fg2 signin-label">{p.label}</span>
      <fieldset class="segmented" aria-label={p.label}>
        <For each={p.of}>
          {(t, i) => (
            <button
              type="button"
              class="btn sm"
              classList={{ on: p.on === (i() === 1) }}
              aria-pressed={p.on === (i() === 1)}
              onClick={() => p.set(i() === 1)}
            >
              {t}
            </button>
          )}
        </For>
      </fieldset>
    </div>
  );
  let field: HTMLInputElement | undefined;
  queueMicrotask(() => field?.focus());

  return (
    <div class="scroll spring-new">
      <form
        class="org-form"
        onSubmit={(e) => {
          e.preventDefault();
          if (ready()) void create();
        }}
      >
        <h2>New Spring Boot application</h2>
        <label class="signin-row">
          <span class="fg2 signin-label">Name</span>
          <input
            ref={field}
            class="input grow"
            value={name()}
            placeholder="Order service"
            onInput={(e) => setName(e.currentTarget.value)}
          />
        </label>
        <label class="signin-row">
          <span class="fg2 signin-label">Group</span>
          <input
            class="input mono grow"
            value={group()}
            spellcheck={false}
            onInput={(e) => setGroup(e.currentTarget.value)}
          />
        </label>
        <Two label="Language" of={["Java", "Kotlin"]} on={kotlin()} set={setKotlin} />
        <Two label="Build" of={["Maven", "Gradle"]} on={gradle()} set={setGradle} />
        <div class="signin-row">
          <span class="fg2 signin-label">Java</span>
          <Choice
            label="Java version"
            value={java()}
            options={["17", "21", "25"].map((v) => ({ value: v, label: v }))}
            choose={setJava}
          />
        </div>
        <div class="signin-row">
          <span class="fg2 signin-label">Spring Boot</span>
          <Show
            when={boots()?.length}
            fallback={
              <span class="meta">
                {boots.error
                  ? say(boots.error)
                  : boots.loading
                    ? "Reading the versions…"
                    : "No version is on this computer."}
              </span>
            }
          >
            <Choice
              label="Spring Boot version"
              value={bootNow()}
              options={(boots() ?? []).map((v) => ({ value: v, label: v }))}
              choose={setBoot}
            />
          </Show>
          <Show when={!online()}>
            <button type="button" class="btn ghost sm" onClick={() => setOnline(true)}>
              Look in Maven Central
            </button>
          </Show>
        </div>
        <Show when={kotlin()}>
          <div class="signin-row">
            <span class="fg2 signin-label">Kotlin</span>
            <span class="meta">
              {kotlins()?.[0] ?? "No version is on this computer. Look in Maven Central."}
            </span>
          </div>
        </Show>
        <fieldset>
          <legend>What it needs</legend>
          <div class="spring-parts">
            <For each={PARTS}>
              {([id, label]) => (
                <label class="org-pick">
                  <input
                    type="checkbox"
                    checked={parts().includes(id) && !(id === "lombok" && kotlin())}
                    disabled={id === "lombok" && kotlin()}
                    onChange={() => flip(id)}
                  />
                  <span class="truncate">{label}</span>
                </label>
              )}
            </For>
          </div>
        </fieldset>
        <p class="meta truncate">
          {dir() ? `Goes into ${root().split("/").pop()}/${dir()}` : "Give it a name first."}
        </p>
        <div class="signin-row">
          <button type="submit" class="btn primary" disabled={!ready()}>
            Create
          </button>
          <button type="button" class="btn ghost" onClick={() => closeView(props.view.id)}>
            Cancel
          </button>
          <span class="signin-error grow" role="status">
            {error()}
          </span>
        </div>
      </form>
    </div>
  );
}
