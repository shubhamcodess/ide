/**
 * The name for the commits of one project, chosen where it is shown: in the
 * commit box and the bottom bar. A choice holds for this project only; what a
 * company's projects take is set in Settings, Accounts.
 */
import { failed } from "./access";
import { openAccounts } from "./commands";
import {
  type IdCheck,
  type Identity,
  idTick,
  newId,
  readIdentities,
  setIdTick,
  setNameAsk,
  whoText,
} from "./identity";
import { type MenuEntry, openContextMenu } from "./menu";
import { notify } from "./notify";
import { call } from "./rpc";

const short = (root: string) => root.split(/[\\/]/).filter(Boolean).pop() ?? root;

/** The identity a project commits with, when it is one of the list. */
export const inUse = (c: IdCheck, all: Identity[]) =>
  all.find((i) => i.email === c.effective.email && i.name === c.effective.name);

/** Every name there is, the one in use ticked, the one its rules want marked. */
export function whoEntries(
  c: IdCheck,
  all: Identity[],
  act: { use: (id?: string) => void; add: () => void; manage: () => void },
): MenuEntry[] {
  const now = inUse(c, all);
  const pinned = c.rule?.scope === "worktree";
  return [
    { label: `Commits in ${short(c.root)} are made as`, heading: true },
    ...(!now && c.effective.email
      ? [
          {
            label: c.effective.name || c.effective.email,
            meta: c.effective.name ? (c.effective.email ?? "") : "",
            about: "As Git is set up here",
            checked: true,
            run: () => {},
          },
        ]
      : []),
    ...all.map((i) => ({
      label: i.name,
      meta: i.email,
      checked: i === now,
      ...(i.id === c.by_rule?.id && i !== now ? { about: "What your settings say for it" } : {}),
      run: () => {
        if (i !== now) act.use(i.id);
      },
    })),
    "-",
    ...(pinned && c.by_rule
      ? [
          {
            label: "Follow the settings again",
            meta: c.by_rule.email ?? "",
            run: () => act.use(),
          },
        ]
      : []),
    { label: "Add another…", run: act.add },
    { label: "Names for each company…", run: act.manage },
  ];
}

/** Commits of this project get this name from now on; without one, what the rules say. */
export async function takeName(root: string, identity?: string) {
  try {
    const r = await call<{ applied: Identity }>("git.identity.apply", {
      root,
      ...(identity ? { identity } : {}),
    });
    notify({
      kind: "success",
      text: `New commits in ${short(root)} are made as ${whoText(r.applied)}. Those made before keep their name.`,
    });
  } catch (e) {
    failed(e);
  }
  setIdTick(idTick() + 1);
}

/** A name that only Git knew goes into the list before another takes its place: one can go back to it. */
async function keep(c: IdCheck, all: Identity[]) {
  const { name, email } = c.effective;
  if (!name || !email || inUse(c, all)) return;
  const id = newId(
    email,
    all.map((i) => i.id),
  );
  await call("git.identity.save", { id, name, email }).catch(() => {});
}

/** The menu over the button that shows the name. */
export async function openWho(root: string, at: HTMLElement) {
  try {
    const [c, l] = await Promise.all([
      call<IdCheck>("git.identity.check", { root }),
      readIdentities(),
    ]);
    const all = l.identities ?? [];
    const r = at.getBoundingClientRect();
    openContextMenu(
      r.left,
      r.bottom + 4,
      whoEntries({ ...c, root }, all, {
        use: (id) => void keep(c, all).then(() => takeName(root, id)),
        add: () => {
          void keep(c, all).then(() => setIdTick(idTick() + 1));
          setNameAsk(root);
          openAccounts();
        },
        manage: openAccounts,
      }),
      { above: r.top - 4, back: at },
    );
  } catch (e) {
    failed(e);
  }
}
