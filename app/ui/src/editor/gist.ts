/** A gist from the selected lines, or from the whole file when nothing is selected. */
import { isRefusal, openKeys, type Refusal, refused, text } from "../core/access";
import { notify } from "../core/notify";
import { copyToClipboard, openWeb } from "../core/os";
import { openPicker } from "../core/palette";
import { call } from "../core/rpc";
import { type FileAt, textNow } from "./fileActions";
import { activeFile, activeSurface } from "./state";

export async function createGist(f: FileAt) {
  const s = activeFile()?.path === f.path ? activeSurface() : null;
  const picked = s?.selectedText() ?? "";
  const name = f.path.split("/").pop() ?? "file.txt";
  let body: string;
  try {
    body = picked || (await textNow(f));
  } catch (e) {
    notify({ kind: "error", text: text(e) });
    return;
  }
  const lines = body.replace(/\n$/, "").split("\n").length;
  const go = async (isPublic: boolean): Promise<void> => {
    try {
      const r = await call<Refusal | { url: string }>(
        "access.gist",
        { name, text: body, public: isPublic },
        40_000,
      );
      if (isRefusal(r)) {
        refused(r, {}, () => void go(isPublic));
        return;
      }
      notify({
        kind: "success",
        text: `${name} is a gist now.`,
        actions: [
          {
            label: "Copy link",
            run: () =>
              void copyToClipboard(r.url).catch(() =>
                notify({ kind: "error", text: "Copying is not allowed here." }),
              ),
          },
          { label: "Open", run: () => void openWeb(r.url) },
        ],
      });
    } catch (e) {
      const why = text(e);
      notify({
        kind: "error",
        text: why,
        actions: /sign in to/i.test(why)
          ? [{ label: "Sign in", run: () => openKeys({ after: () => void go(isPublic) }) }]
          : undefined,
      });
    }
  };
  openPicker({
    title: `Create a gist from ${picked ? `the selection in ${name}` : name}`,
    placeholder: `${lines} ${lines === 1 ? "line leaves" : "lines leave"} this computer. Look for passwords first.`,
    items: () => [
      {
        id: "secret",
        label: "Secret gist",
        description: "anyone with the link can read it",
        icon: "lock",
        run: () => void go(false),
      },
      {
        id: "public",
        label: "Public gist",
        description: "listed and searchable",
        icon: "user",
        run: () => void go(true),
      },
    ],
  });
}
