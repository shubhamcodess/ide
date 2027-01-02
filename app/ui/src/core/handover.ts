/**
 * A session goes on with another agent (ADR-0145): a new one begins with what
 * was said and done so far, put together by the IDE. It stands in the box first;
 * the person reads it, changes what they want to say, and sends it.
 */
import { failed } from "./access";
import {
  type Account,
  accounts,
  accountsFor,
  draftOf,
  isHere,
  loadAccounts,
  nameOf,
  openAgents,
  quiet,
  select,
  setDraft,
} from "./agents";
import { type Piece, rootsOf, type Session, withPieces } from "./agentText";
import { isOld, tightest, used } from "./agentUsage";
import { notify } from "./notify";
import { openPicker } from "./palette";
import { call } from "./rpc";

const GO_ON = "Go on from here.";
/** What is known of the limits of an account, in a few words, and how full it is. */
function room(a: Account): { says: string; percent: number } {
  const now = Date.now();
  const m = tightest(used()[a.id], now);
  const percent = m && !isOld(m, now) ? (m.percent ?? 0) : 0;
  return { percent, says: percent ? `${Math.floor(percent)} % used` : "" };
}

/** Asks who goes on, those with the most room first; its own account is the last. */
export async function goOnElsewhere(s: Session) {
  if (!accounts()) await loadAccounts().catch(() => undefined);
  const may = accountsFor(...rootsOf(s));
  const others = may
    .filter((a) => a.id !== s.agent)
    .map((a) => ({ a, ...room(a) }))
    .sort((x, y) => Number(x.percent >= 80) - Number(y.percent >= 80) || x.percent - y.percent);
  const own = may.find((a) => a.id === s.agent);
  if (!others.length && !own) {
    notify({ kind: "info", text: "No account may work in the folders of this session." });
    return;
  }
  openPicker({
    title: "Who goes on with it?",
    placeholder: "An agent",
    says: () =>
      [
        others.length
          ? "You see what it is told before it is sent."
          : "No other agent is set up for this folder.",
        s.running && "This one is stopped first.",
      ]
        .filter(Boolean)
        .join(" "),
    items: () => [
      ...others.map(({ a, says }) => ({
        id: a.id,
        label: a.name,
        description: says,
        run: () => void handOver(s, a),
      })),
      ...(own
        ? [
            {
              id: own.id,
              label: `${own.name}, in a new session`,
              description: room(own).says,
              run: () => void handOver(s, own),
            },
          ]
        : []),
    ],
  });
}

/** Puts a new session into the box, ready to be sent. */
export async function handOver(s: Session, to: Account) {
  try {
    // Two at work in the same files would be in each other's way.
    if (!(await quiet(s.chat))) {
      notify({ kind: "error", text: "The agent did not stop yet. Try again in a moment." });
      return;
    }
    const r = await call<{ text: string; leaves: boolean }>(
      "ai.chat.handover",
      { chat: s.chat, to: to.id },
      30_000,
    );
    const piece: Piece = { title: `The work so far, with ${nameOf(s.agent)}`, text: r.text };
    // Words that were not sent yet come along.
    const was = draftOf(s.chat);
    const d = draftOf("");
    setDraft("", {
      text: was.text || d.text || GO_ON,
      pieces: withPieces([piece], [...was.pieces, ...d.pieces]),
      pictures: [...was.pictures, ...d.pictures],
      root: s.root,
      also: s.also ?? [],
      agent: to.id,
      group: s.group ?? undefined,
      team: !!s.team,
      lasting: { ...s.lasting },
      memory: s.memory?.off ? false : undefined,
      from: { chat: s.chat, title: s.title, piece },
    });
    setDraft(s.chat, { text: "", pieces: [], pictures: [] });
    if (isHere(s)) select("");
    openAgents();
    if (r.leaves)
      notify({
        kind: "info",
        text: `So far this stayed on this computer. ${to.name} sends it to its maker.`,
      });
  } catch (e) {
    failed(e);
  }
}
