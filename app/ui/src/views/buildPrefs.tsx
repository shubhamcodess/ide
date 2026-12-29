/** Settings, Build tools: how Maven and Gradle are called, wherever the app calls them. */
import { Show } from "solid-js";
import { pickFolder } from "../core/os";
import { Icon } from "../kit/icons";
import { Group, Line, OnOff } from "./agentParts";
import { type Bindings, linked } from "./buildParts";
import "./buildPrefs.css";

export function BuildPage(props: Bindings) {
  const s = linked(props);
  /** A line of text; empty is the usual. */
  const Text = (p: {
    at: string;
    title: string;
    says: string;
    hint: string;
    folder?: boolean;
    wide?: boolean;
  }) => (
    <Line title={p.title} says={p.says} locked={s.locked(p.at)}>
      <input
        class="input mono build-pref"
        classList={{ wide: p.wide || p.folder }}
        value={s.text(p.at)}
        placeholder={p.hint}
        aria-label={p.title}
        spellcheck={false}
        disabled={s.locked(p.at)}
        onChange={(e) => void s.save(p.at, e.currentTarget.value.trim())}
      />
      <Show when={p.folder}>
        <button
          type="button"
          class="icon-btn"
          title="Choose a folder"
          aria-label={`${p.title}: choose a folder`}
          disabled={s.locked(p.at)}
          onClick={async () => {
            const f = await pickFolder();
            if (f) void s.save(p.at, f);
          }}
        >
          <Icon name="folder" size={14} />
        </button>
      </Show>
    </Line>
  );
  const Switch = (p: { at: string; title: string; says: string }) => (
    <Line title={p.title} says={p.says} locked={s.locked(p.at)}>
      <OnOff
        label={p.title}
        on={s.on(p.at)}
        off={s.locked(p.at)}
        set={(v) => void s.save(p.at, v)}
      />
    </Line>
  );
  return (
    <>
      <Group
        title="Maven"
        says="Used for loading projects, running, testing and the Maven window alike."
      >
        <Text
          {...{
            at: "build.maven.home",
            title: "Maven home",
            folder: true,
            hint: "The project's wrapper, else mvn",
          }}
          says="A Maven of your own in place of the project's wrapper."
        />
        <Text
          {...{
            at: "build.maven.settings_file",
            title: "User settings file",
            wide: true,
            hint: "~/.m2/settings.xml",
          }}
          says="Servers, mirrors and passwords for private repositories."
        />
        <Text
          {...{
            at: "build.maven.local_repository",
            title: "Local repository",
            folder: true,
            hint: "~/.m2/repository",
          }}
          says="Where libraries are kept on this computer."
        />
        <Text
          {...{
            at: "build.maven.vm_options",
            title: "Options of Maven's JVM",
            wide: true,
            hint: "-Xmx2g",
          }}
          says="Given as MAVEN_OPTS."
        />
        <Text
          {...{
            at: "build.maven.arguments",
            title: "More arguments",
            wide: true,
            hint: "-Dkey=value",
          }}
          says="Added to every call."
        />
        <Text
          {...{ at: "build.maven.threads", title: "Threads", hint: "1" }}
          says="Builds modules side by side: a number, or 1C for one of each core."
        />
        <Switch
          at="build.maven.offline"
          title="Work offline"
          says="Only what is on this computer."
        />
        <Switch
          at="build.maven.update_snapshots"
          title="Always look for newer snapshots"
          says="Slower: the servers are asked at every build."
        />
      </Group>
      <Group
        title="Gradle"
        says="Used for loading projects, running, testing and the Gradle window alike."
      >
        <Text
          {...{
            at: "build.gradle.home",
            title: "Gradle home",
            folder: true,
            hint: "The project's wrapper, else gradle",
          }}
          says="A Gradle of your own in place of the project's wrapper."
        />
        <Text
          {...{
            at: "build.gradle.user_home",
            title: "Gradle user home",
            folder: true,
            hint: "~/.gradle",
          }}
          says="Its caches, and gradle.properties with your passwords."
        />
        <Text
          {...{
            at: "build.gradle.vm_options",
            title: "Options of Gradle's JVM",
            wide: true,
            hint: "-Xmx2g",
          }}
          says="In place of org.gradle.jvmargs of the project."
        />
        <Text
          {...{
            at: "build.gradle.arguments",
            title: "More arguments",
            wide: true,
            hint: "--build-cache",
          }}
          says="Added to every call."
        />
        <Switch
          at="build.gradle.offline"
          title="Work offline"
          says="Only what is on this computer."
        />
      </Group>
    </>
  );
}
