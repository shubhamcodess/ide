# ADR-0049: XML editing, and loading build changes in place

- Status: Accepted
- Date: 2026-12-22
- Principles: 3 (correct before clever), 9 (seamless product feel)
- Builds on: ADR-0040 (libraries), ADR-0043 (trust), ADR-0047

## Context

`pom.xml` was plain text: no colours, no word about a wrong tag. A changed build
file could be loaded only by restarting the Java server, from a message that goes
away. IntelliJ colours and checks it and has a button in the editor.

## Decision

- **XML is a language of the syntax engine** (`mod-lang-xml`, grammar
  `tree-sitter-xml`), for documents only. The search index does not get it: tags
  are no names to look for among classes.
- **Its problems come from a check of our own**, not from the grammar, which only
  knows "syntax error". A spec may now bring a `check` and `extra_tokens`
  (`${...}` has no node of its own).
- **Typing help is in the editor** (closing tags, both names of a pair, Enter,
  indent, the pair marked): it must act before the next key.
- **`lsp.load_build`** runs the build tool, then writes the generated project anew;
  the running server takes the libraries with its files open. It restarts only
  when the build asks for another Java version. A failed build changes nothing and
  says the tool's own reason. It needs a trusted folder.
- **The button is among the editor's tools** of `pom.xml` and Gradle files: a quiet
  icon when all is loaded, in the accent colour with words when it is not
  (`lsp.build_state`: the build files against the last resolved ones).

## Consequences

- One more grammar in the binary (about 100 KB).
- Not yet: completion of POM elements and of library names and versions, going to
  a parent or module, and problems of the build model (a missing version) in the file.
