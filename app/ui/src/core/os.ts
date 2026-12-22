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

/** Native folder picker; `undefined` when not running in the shell. */
export async function pickFolder(): Promise<string | null | undefined> {
  const dialog = tauri()?.dialog;
  if (!dialog) return undefined;
  return dialog.open({ directory: true, multiple: false });
}

/** Opens a web page in the person's own browser. */
export async function openWeb(url: string) {
  const core = tauri()?.core;
  if (core) await core.invoke("open_web", { url });
  else window.open(url, "_blank", "noopener,noreferrer");
}
