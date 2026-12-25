# ADR-0085: What hands do in the editor: steps from the syntax tree, templates of our own, app keys first

Status: accepted (2026-12-26)

## Context

Several cursors, a selection that grows, whole lines moved, live templates,
postfix completion, surround with and bookmarks are used many times an hour
(northstar §20 U6c part 3, §24.8). They have to work at once when a file
opens, the same in Java and Kotlin, and without a language server.

## Decision

1. **The daemon's syntax tree says what a selection grows by and which values
   end at a dot** (`doc.around`, `doc.ending`). No grammar comes to the window.
   A file without a grammar grows by word, brackets on the line, line and
   paragraph, worked out in the window.
2. **Templates are ours**, for Java and Kotlin, in one format: `${name}` to fill
   in, `${}` where the cursor ends, `$CLASS$`, `$METHOD$` and the like from the
   code. Words behind a value (`users.for`) take the shortest or the longest value
   by what they are for. Missing imports come with them. A project for Java before
   10 gets the type in place of `var`.
3. **One's own templates are a setting** (`editor.templates`) and come before one
   that is built in with the same word. With `$SELECTION$` they are offered by
   *Surround with*.
4. **Tab** expands a word that is a template, else takes what the list has
   chosen, else indents. A choice made by going down the list always wins.
5. **In the code a key of the app comes before the editor library's own.** The
   window listens first, for keys with a modifier and function keys only. A letter
   that is typed asks nothing.
6. **Bookmarks are a setting** (`editor.bookmarks`), not a file of the project:
   path, line, what the line says, a key, a few words. They follow typing in the
   window; a file changed elsewhere is searched for the line that says the same.
7. **Closed and pinned tabs are part of the arrangement** kept with the window.

## Other ways

- Selection ranges and postfix words of the language servers: Java has both,
  Kotlin has not, and neither answers in the first seconds.
- A second grammar in the window: size, and two answers about one file.
- Templates of another editor read as they are: their variables call functions
  we do not have.

## Consequences

- No new dependency. The code for templates loads with completion.
- A bookmark on a line that is deleted goes with it, and undo does not bring it
  back.
- Kotlin variables inside a body are no longer listed as members of the class,
  in the structure and in the search for symbols.
- Typing a letter costs what it did: 7 to 9 of 150 keys took longer than 16 ms,
  7 before the change, in a Java file of 1,500 lines.
