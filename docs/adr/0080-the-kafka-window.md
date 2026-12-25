# ADR-0080: The Kafka window: reads that stop, clusters of a folder, a question before each write

Status: accepted (2026-12-25)

## Context

The Kafka module (ADR-0029) answers one question at a time: a read ran until
its limit or its time, and nothing could end it. A window needs a read that
stops when asked, goes on where it ended and shows what is new. It also has to
say, before anything is written, which cluster is meant, and it must not
become a second place that decides what may be written.

## Decision

- **A read has an id, given by the caller.** `kafka.consume.stop` ends it; what
  was read until then is still answered. The answer tells for each partition
  where to go on (`from: "next"`). Following is a chain of such reads, each
  open until something comes or its time is over: no subscription, nothing left
  behind when the window closes. No consumer group is joined and no offset is
  kept on the cluster.
- **The end of a partition is told by the broker**, not guessed from the last
  offset, so a topic written in transactions does not wait for the time limit.
- **JSON is shown as it was sent.** The window asks for text, so long numbers
  keep each digit; it lays the text out without reading the numbers.
- **A cluster belongs to a folder or to everywhere**, as saved requests do
  (D-216). A new one can be tried before it is saved: `kafka.cluster.test`
  takes the profile with its passwords and keeps nothing. A password goes to
  the keychain by a command of its own and is never answered; renaming a
  cluster moves its passwords, removing it deletes them.
- **The daemon decides what may be written, the window only asks for it.** It
  sends the `confirm` that D-080 wants: nothing for a cluster on this computer,
  a yes for each write elsewhere, the cluster's name typed in production. The
  question stands in the window under the cluster's name; changing the cluster
  or the part of the window answers it with no.
- **Offsets are moved in two steps.** The daemon's dry run is shown first, and
  the button that applies it is there only while the question is the same. A
  time such as `2h` is fixed when it is looked at.
- **A topology is drawn by our own code** from the graph JSON: columns by the
  longest way, few crossings, long lines around the boxes, circles broken.
  Sources and sinks are not boxes of their own; their topics are.

## Consequences

- Following costs one open request, and nothing while the window is hidden.
- The window keeps the last 5,000 messages of a topic and the reads of six
  topics; more goes to a file.
- An export reads the topic again, so it can hold messages that came since.
- A broker that does not let a person list groups still answers for a group
  whose name is typed.
