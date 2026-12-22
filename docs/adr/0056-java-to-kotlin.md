# ADR-0056: Java to Kotlin by our own converter

- Status: Accepted
- Date: 2026-12-23
- Principles: 2 (local first), 3 (correct before clever), 6 (lean)
- Builds on: ADR-0050 (types from other formats)

## Context

IntelliJ's converter is part of its Kotlin plug-in and needs the IDE around it. A language
model could write Kotlin, but not the same program every time, and code would leave the
computer.

## Decision

- **A converter on the syntax tree** (`code.to_kotlin`, `mod-shapes`). Getters and setters
  become properties, Lombok is written out, statics go into a companion, records become
  `@JvmRecord data class`, `switch` becomes `when`, null is followed through the file.
  Comments and empty lines stay.
- **What the file does not say is guessed the safe way and noted with its line.** Enums
  of constants after `case` are looked up in the index; two that fit are no answer.
- **Java with a syntax error is refused.** Nothing is dropped in silence.
- **The Kotlin goes beside the Java, which stays** until the person deletes it from the
  notice (to the trash).

## Consequences

- The tests compile and run a converted program with the real compiler and compare what it
  prints (`KOTLIN_HOME`). Of files from real projects, converted one at a time beside the
  rest in Java, most compile as they are; the others need a type or a null looked at.
- One file at a time: Kotlin callers are not changed. A record prints its values the
  way a Kotlin data class does.
