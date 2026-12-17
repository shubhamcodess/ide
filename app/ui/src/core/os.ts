/**
 * OS functions the desktop shell provides through Tauri (D-093: OS only, never
 * features). In browser mode they are absent and callers fall back.
 */
interface TauriGlobal {
  dialog?: { open(o: { directory: boolean; multiple: boolean }): Promise<string | null> };
}

const tauri = () => (window as { __TAURI__?: TauriGlobal }).__TAURI__;

export const inShell = () => tauri() !== undefined;

/** Native folder picker; `undefined` when not running in the shell. */
export async function pickFolder(): Promise<string | null | undefined> {
  const dialog = tauri()?.dialog;
  if (!dialog) return undefined;
  return dialog.open({ directory: true, multiple: false });
}
