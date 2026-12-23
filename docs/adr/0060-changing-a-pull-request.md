# ADR-0060: What changes a pull request looks first and goes by its rules

- Status: Accepted
- Date: 2026-12-23
- Decision: D-195, D-196, D-197
- Details: ADR-0057 (keys in practice), ADR-0059 (a review is sent as a whole)

## Context

Opening, merging, closing, running checks again and taking a suggestion change
what everybody sees. The answer to such a request can get lost, somebody else
may have pushed or merged a moment ago, and an administrator's key may do things
the rules of the repository forbid to everybody else.

## Decision

- **Look first, then act.** Each change reads how things stand and says so when
  it was done already: a second *Open* shows the one that is there, a second
  *Merge* says it is merged. Nothing is repeated blindly after a lost answer.
- **The commit that was seen is the commit that is changed.** The head goes
  along with a merge and a suggestion; when the branch moved on, the server
  refuses and the page reads again.
- **The rules are never gone past**, also when the key could. What blocks a merge
  is said in words; *when the rules are met* (auto-merge) or the merge queue is
  offered where the repository has it. Only ways the repository allows are shown.
- **Pushing stays with Git.** The form pushes the branch by the same command as
  *Changes*, with its branch rules and author check, and never by force. A pull
  request is opened only when the server has the commit that was shown.
- **What came after the main step is told apart.** When a pull request is open
  but a reviewer or label was refused, or merged but the branch not deleted, it
  counts as done and what is left is named.
- **A suggestion becomes a commit on the server.** GitHub's API has no call for
  its own button. The app makes the commit with `createCommitOnBranch`, so no
  folder here changes and the commit is signed by GitHub. Only when the comment
  holds that very code, its lines are of the newest commit, and the file is an
  ordinary one (that call cannot keep the executable bit). The author of the
  suggestion is named in the commit, as GitHub does.

## Alternatives

- Merging locally and pushing: goes past checks, queue and rules.
- Taking a suggestion through a local commit and a push: needs the right branch
  open and clean; *Put it into the file* is there for that.

## Consequences

- Checks can be run again only where they are GitHub Actions; others open on
  the web.
- A folder that has the branch gets a taken suggestion with its next pull.
