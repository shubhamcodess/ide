"""Tasks from the public Java exercises of Aider's polyglot benchmark, chosen by a fixed seed.

The agent sees the first half of the test methods; the whole test class judges the result afterwards.
"""
import random
import re
import shutil
from pathlib import Path

SEED = 2026


CHOSEN = ["change", "ocr-numbers", "rest-api", "wordy", "two-bucket", "bowling", "go-counting", "transpose", "sgf-parsing",
          "protein-translation"]
KEPT = Path(__file__).resolve().parent / "public"  # copies of these ten, copyright Exercism, MIT licence


def chosen(source, count=10):
    """How CHOSEN was found, from a checkout of the benchmark."""
    names = sorted(p.name for p in (Path(source) / "java/exercises/practice").iterdir())
    return random.Random(SEED).sample(names, count)


def end_of_block(text, at):
    """The place after the brace that closes the first one from `at`, strings and comments left aside."""
    depth, i = 0, text.index("{", at)
    while i < len(text):
        if text.startswith('"""', i):
            i = text.index('"""', i + 3) + 3
            continue
        if text.startswith("//", i):
            i = text.index("\n", i)
            continue
        if text[i] in "\"'":
            quote, i = text[i], i + 1
            while text[i] != quote:
                i += 2 if text[i] == "\\" else 1
        elif text[i] == "{":
            depth += 1
        elif text[i] == "}":
            depth -= 1
            if depth == 0:
                return i + 1
        i += 1
    raise ValueError("no end")


def halve(text):
    starts = [m.start() for m in re.finditer(r"^[ \t]*@Test\b", text, re.M)]
    keep = (len(starts) + 1) // 2
    for start in reversed(starts[keep:]):
        text = text[:start].rstrip() + "\n" + text[end_of_block(text, start):]
    return text, keep, len(starts)


def make(name, project, hidden):
    base = KEPT / name
    project, hidden = Path(project), Path(hidden)
    shutil.copytree(base / "src/main/java", project / "src/main/java")
    seen, every = 0, 0
    for test in (base / "src/test/java").rglob("*.java"):
        text = re.sub(r"^[ \t]*@Disabled.*\n", "", test.read_text(), flags=re.M).replace("import org.junit.jupiter.api.Disabled;\n", "")
        part, some, all_ = halve(text)
        seen, every = seen + some, every + all_
        where = test.relative_to(base)
        for root, content in ((hidden, text), (project, part)):
            (root / where).parent.mkdir(parents=True, exist_ok=True)
            (root / where).write_text(content)
    words = "\n\n".join((base / "docs" / f).read_text().strip() for f in ("instructions.md", "instructions.append.md")
                        if (base / "docs" / f).exists())
    files = ", ".join(str(f.relative_to(project)) for f in sorted((project / "src/main/java").rglob("*.java")))
    return f"{words}\n\nImplement this in {files}.", seen, every
