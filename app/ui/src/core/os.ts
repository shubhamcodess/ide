/**
 * OS functions the desktop shell provides through Tauri (D-093: OS only, never
 * features). In browser mode they are absent and callers fall back.
 */
interface TauriGlobal {
  dialog?: { open(o: { directory: boolean; multiple: boolean }): Promise<string | null> };
  core?: { invoke(cmd: string, args?: Record<string, unknown>): Promise<unknown> };
}

const tauri = () => (window as { __TAURI__?: TauriGlobal }).__TAURI__;

export const inShell = () => tauri() !== undefined;

/** The window starts anew once the local service has ended (in the shell only). */
export async function restartShell() {
  await tauri()?.core?.invoke("restart_app");
}

/** Native folder picker; `undefined` when not running in the shell. */
export async function pickFolder(): Promise<string | null | undefined> {
  const dialog = tauri()?.dialog;
  if (!dialog) return undefined;
  return dialog.open({ directory: true, multiple: false });
}

/** Native picker for one file; `undefined` when not running in the shell. */
export async function pickFile(): Promise<string | null | undefined> {
  return tauri()?.dialog?.open({ directory: false, multiple: false });
}

/** What the system calls its file manager. */
export const fileManager = () =>
  /Mac/.test(navigator.platform)
    ? "Finder"
    : /Win/.test(navigator.platform)
      ? "Explorer"
      : "the file manager";

/** Shows a file or folder in the system's file manager (in the shell only). */
export async function showFile(path: string) {
  await tauri()?.core?.invoke("show_file", { path });
}

/**
 * Saves a text where the person says. Gives the file, `null` when they changed
 * their mind, and `undefined` in a browser, which puts it among the downloads.
 */
export async function saveText(name: string, text: string): Promise<string | null | undefined> {
  const core = tauri()?.core;
  if (core) return (await core.invoke("save_text", { name, text })) as string | null;
  const url = URL.createObjectURL(new Blob([text], { type: "text/plain" }));
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 10_000);
  return undefined;
}

/** Asks where a file goes that is not written yet; `null` when they changed their mind. */
export const choosePlace = async (name: string) =>
  (await tauri()?.core?.invoke("choose_place", { name })) as string | null | undefined;
/** Moves a finished export to a place from `choosePlace`. */
export async function keepFile(from: string, to: string) {
  await tauri()?.core?.invoke("keep_file", { from, to });
}

/** Kinds that an app shows and none runs; the shell checks the same list. */
export const opensOutside = (path: string) =>
  /\.(html?|pdf|png|jpe?g|gif|webp|svg|csv|tsv|xlsx?|docx?|pptx?|md|txt|log|json|xml|ya?ml)$/i.test(
    path,
  );

/** Opens a file in the app the system has for it (in the shell only). */
export async function openFile(path: string) {
  await tauri()?.core?.invoke("open_file", { path });
}

/** Copies text; the shell does it, as the page may only in the moment of a click. */
export async function copyToClipboard(text: string) {
  const core = tauri()?.core;
  if (core) await core.invoke("copy_text", { text });
  else await navigator.clipboard.writeText(text);
}

/** Puts files on the system's clipboard, for its file manager too (in the shell only). */
export async function copyFiles(paths: string[]) {
  await tauri()?.core?.invoke("copy_files", { paths });
}

/** Files on the system's clipboard; `undefined` where it cannot be asked (a browser). */
export async function filesOnClipboard(): Promise<string[] | undefined> {
  const core = tauri()?.core;
  if (!core) return undefined;
  const list = await core.invoke("paste_files");
  return Array.isArray(list) ? list.map(String) : [];
}

/** The text on the clipboard. */
export async function readClipboard(): Promise<string> {
  const core = tauri()?.core;
  return core ? String(await core.invoke("paste_text")) : navigator.clipboard.readText();
}

/** Opens a web page in the person's own browser. */
export async function openWeb(url: string) {
  const core = tauri()?.core;
  if (core) await core.invoke("open_web", { url });
  else window.open(url, "_blank", "noopener,noreferrer");
}
