/**
 * Who writes a commit message: the account of the settings, else the usual one
 * for the repository, else nobody and the rules fill it. The list of accounts
 * is only asked for where agents are used.
 */
import { commitAgent, used } from "./agentPrefs";
import { call } from "./rpc";

export interface Writer {
  id: string;
  name: string;
}
export const NOBODY = "rules";

/** The accounts that may write in this repository, the one to use first. */
export async function writersFor(root: string): Promise<Writer[]> {
  const set = commitAgent();
  if (!used() && (!set || set === NOBODY)) return [];
  const agents = await import("./agents");
  if (!agents.accounts()) await agents.loadAccounts();
  const list = agents.accountsFor(root);
  const first = list.find((a) => a.id === set) ?? agents.accountFor(root);
  return [...list]
    .sort((a, b) => Number(b === first) - Number(a === first))
    .map((a) => ({ id: a.id, name: a.name }));
}
export const stopWriting = (root: string) =>
  call("ai.commit.stop", { root }).catch(() => undefined);
