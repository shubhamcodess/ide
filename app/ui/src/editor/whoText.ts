/** What a commit message points to, and small words about who and when. */

export interface MessageRefs {
  /** Pull request numbers, as a server writes them on merging. */
  pulls: number[];
  tickets: string[];
}

/** Names that look like tickets and are not. */
const NOT_TICKETS = /^(UTF|SHA|ISO|RFC|AES|RSA|MD|TLS|SSL|HTTP|JDK|JRE|JEP|JSR|CVE|CWE|PEP|X)$/;

export function refsIn(message: string): MessageRefs {
  const pulls = new Set<number>();
  // "Fix the total (#12)", "Merge pull request #12 from …"; GitLab: "See merge request a/b!12".
  for (const m of message.matchAll(/(?:\(#|pull request #|merge request [\w./-]*!)(\d{1,9})\b/gi))
    pulls.add(Number(m[1]));
  const tickets = new Set<string>();
  for (const m of message.matchAll(/(?<![\w-])([A-Z][A-Z0-9]{1,9})-\d{1,7}(?![\w-])/g))
    if (!NOT_TICKETS.test(m[1] ?? "")) tickets.add(m[0]);
  return { pulls: [...pulls], tickets: [...tickets] };
}

/** The page of a pull request or a commit on the repository's server. */
export function pageOf(web: string, what: "pull" | "commit", id: string | number): string {
  const host = web.split("/")[2] ?? "";
  if (/gitlab/i.test(host))
    return `${web}/-/${what === "pull" ? "merge_requests" : "commit"}/${id}`;
  if (/bitbucket/i.test(host))
    return `${web}/${what === "pull" ? "pull-requests" : "commits"}/${id}`;
  return `${web}/${what}/${id}`;
}

/** `https://…/browse/{ticket}` filled in; nothing when it is no web address with a place for one. */
export function ticketPage(pattern: unknown, ticket: string): string | null {
  if (typeof pattern !== "string" || !/^https?:\/\//.test(pattern) || !pattern.includes("{ticket}"))
    return null;
  return pattern.replaceAll("{ticket}", encodeURIComponent(ticket));
}

/** How new each time is among all of them: 0 the oldest, `steps` - 1 the newest. */
export function ages(times: number[], steps = 6): Map<number, number> {
  const all = [...new Set(times)].sort((a, b) => a - b);
  const last = Math.max(1, all.length - 1);
  return new Map(all.map((t, i) => [t, Math.round((i / last) * (steps - 1))]));
}

/** Who wrote these lines, the most lines first, and the newest commit among them. */
export function authorsOf<T extends { who: string; time: number; sha: string }>(lines: T[]) {
  const count = new Map<string, number>();
  let last: T | undefined;
  for (const l of lines) {
    count.set(l.who, (count.get(l.who) ?? 0) + 1);
    if (!last || l.time > last.time) last = l;
  }
  return {
    names: [...count].sort((a, b) => b[1] - a[1]).map(([n]) => n),
    last,
  };
}

/** A name as the editor shows it: without what a directory adds, as in "Mia Berg (External - Acme)". */
export const shortName = (name: string) => name.replace(/\s*[([][^()[\]]*[)\]]\s*$/, "") || name;
