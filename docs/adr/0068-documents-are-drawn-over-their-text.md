# ADR-0068: Documents and comments are drawn over their text

Status: accepted (2026-12-24). Adds to ADR-0031 and ADR-0052.

## Context

Markdown files and the comments of Java and Kotlin were shown as they are
typed. The product owner wants to read both in a good form by default, to
write in that form, to get back to the source with one click, and wants it
never to fail on a file. Editors that show a page beside the source keep two
views of one text; editors with a document model of their own write the file
anew and change what the person did not touch.

## Decision

- **The text of the file stays the only truth.** A Markdown file as a page is
  the same editor with the same document; what is seen is drawn over it. Undo,
  save, find, Git and the language of the file know nothing of the page, and a
  byte that was not written on is not changed.
- **A reader of our own** (`kit/doc/read.ts`, no dependency) turns Markdown
  into data that knows the place of everything. What it does not understand
  stays text. It cannot fail, and its time grows with the text only: tests
  feed it thousands of broken texts and long runs of single marks.
- **One drawing for all**: pages, comments of the code, and text of pull
  requests. Every element is made by us. HTML in a text goes through a short
  list of tags; scripts, styles, events and frames never arrive.
- **Nothing is asked from the web.** Pictures beside the text come from the
  daemon as data (`file.picture`, pictures only, inside the project). One on
  the web is a word with its address.
- **A mark shows only where the cursor is.** Tables are written in their
  cells, boxes of tasks are ticked, code keeps the colours of its language.
- **Comments** (`/** */`, `/* */`, `//`) of Java, Kotlin, Groovy and Scala are
  drawn in place of their lines, with symbols that lead to their declaration.
  The cursor in one, a double click or its icon in the gutter shows the
  source; a right-click on the icon switches all. Code put aside behind `//`
  stays code.
- **Colours of the other files of a service** (HTML with Thymeleaf, CSS,
  JavaScript, Groovy, Markdown, CSV, `.http` and more) come from readers in
  `mod-lang-config`. They report only what is surely wrong.

## Consequences

- A page is not CommonMark to the letter: rare forms are shown as text.
- Mermaid and maths stay code for now.
- The heights of what is drawn are known only on screen; long documents
  estimate them until they are scrolled to.
