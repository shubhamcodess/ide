# ADR-0089: Known holes in libraries come from OSV, asked only when allowed

Status: accepted (2026-12-26)

## Context

A build file names libraries whose security holes are published. The paid IDEs
mark them in place. To know them, names and versions of libraries have to leave
the computer, and for a company that alone can be more than it wants to tell.

## Decision

1. **The open database OSV** (`api.osv.dev`) is asked: free, no account, Maven
   names, and one question can hold many libraries.
2. **Off until allowed.** The setting `build.library_holes` is off; the person
   switches it on, or the organisation decides it for them. The text beside the
   switch says what is sent: names and versions, nothing else.
3. **An organisation's own copy** can be named (`build.library_holes_url`); then
   nothing goes to the public one. It goes through the network allow-list like
   every other address, and redirects are not followed with the question.
4. **What is used, not what is written**: the versions of the resolved class
   path, so libraries that others bring are included.
5. **Answers are kept** in the cache folder for a day. Build files are marked
   from them alone; opening a file asks nobody.
6. **In the file**: the library is marked with the worst hole, and a fix writes
   the first version that closes all of them where the version stands. A window
   lists all of them, tests apart.

## Consequences

- No scan of our own code, only of libraries, and only what OSV knows.
- Without a resolved class path there is nothing to ask about.
- Which library brings another one is not said yet.
