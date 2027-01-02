/** Settings of updates. The shell reads them for itself (ADR-0146). */
import { notify } from "../core/notify";
import { inShell } from "../core/os";
import { savePref } from "../core/prefs";
import { lookForUpdate } from "../core/updates";
import { Select } from "../kit/Select";
import "./update.css";

interface From {
  effective: (key: string) => unknown;
  locked: (key: string) => boolean;
  saved: () => void;
}
/** A version as it is written, such as 1.2.0 or 1.2.0-beta.3. */
export const isVersion = (v: string) => /^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$/.test(v);

export function updateRows(f: From) {
  const section = "Updates";
  const save = async (key: string, v: string) => {
    if (await savePref(key, v)) f.saved();
  };
  const pick = (key: string, title: string, usual: string, options: [string, string][]) => () => (
    <Select
      label={title}
      off={f.locked(key)}
      value={String(f.effective(key) ?? usual)}
      options={options.map(([value, label]) => ({ value, label }))}
      onChange={(v) => void save(key, v)}
    />
  );
  const text =
    (key: string, title: string, hint: string, ok: (v: string) => boolean, wrong: string) => () => (
      <input
        class="input mono value"
        placeholder={hint}
        value={String(f.effective(key) ?? "")}
        aria-label={title}
        disabled={f.locked(key)}
        spellcheck={false}
        onChange={(e) => {
          const v = e.currentTarget.value.trim();
          if (v && !ok(v)) return void notify({ kind: "error", text: wrong });
          void save(key, v);
        }}
      />
    );
  const looks = pick("updates.mode", "Look for updates", "auto", [
    ["auto", "Every day"],
    ["asked", "Only when I ask"],
    ["off", "Never"],
  ]);
  return [
    {
      key: "updates.mode",
      section,
      title: "Look for updates",
      description:
        "Only looks: nothing is downloaded before you click. Nothing about you or your projects is sent.",
      control: () => (
        <div class="update-row">
          {looks()}
          {inShell() && (
            <button type="button" class="btn sm" onClick={() => void lookForUpdate(true)}>
              Look now
            </button>
          )}
        </div>
      ),
    },
    {
      key: "updates.channel",
      section,
      title: "Which versions",
      description: "Beta versions come earlier and are tried less.",
      control: pick("updates.channel", "Which versions", "stable", [
        ["stable", "Finished ones"],
        ["beta", "Beta versions too"],
      ]),
    },
    {
      key: "updates.hold",
      section,
      title: "Newest version allowed",
      description: "Nothing newer than this is offered. Empty: no limit.",
      control: text(
        "updates.hold",
        "Newest version allowed",
        "1.2.0",
        isVersion,
        "A version looks like 1.2.0.",
      ),
    },
    {
      key: "updates.address",
      section,
      title: "Another place for updates",
      description:
        "A server of your company with the same lists and files. They still have to be signed by us.",
      control: text(
        "updates.address",
        "Another place for updates",
        "https://",
        (v) => /^https:\/\/\S+$/.test(v),
        "The address begins with https://.",
      ),
    },
  ];
}
