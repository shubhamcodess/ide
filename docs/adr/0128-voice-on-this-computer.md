# 0128. Talking to agents and hearing them, on this computer

Status: accepted, 2026-12-28. Carries out D-312 (northstar U7h).

## Context
One wants to say what an agent is to do, with the words in the box while one speaks, names of the project
and terms of the trade written right, and slips taken back as one says them. No sound may leave the
computer, nothing may be fetched unasked, and nothing may run while nobody talks.

Measured on 2026-12-28 on an Apple M4 Pro with Metal: 8 sentences about code, each in 4 synthetic voices,
clean and with noise (64 recordings). Real speech and accents were not measured.

| Model | Wrong words, clean / noisy | A whole sentence | Memory | Download |
|---|---|---|---|---|
| Parakeet Unified EN 0.6b, Q4_K_M, told the project's names | 3.1 % / 3.7 % (5.5 / 5.7 without) | about 60 ms | 312 MB | 477 MB |
| Moonshine streaming medium, Q8 | 2.8 % / 4.4 % | about 190 ms | about 640 MB | 296 MB |
| Nemotron 3.5 streaming, Q4_K_M | 9.4 % / 11.7 % | 75 to 98 ms | 435 MB | 496 MB |

Phonon 31M reads one sentence in about 0.2 s on two threads of the CPU, in a process that ends after it.

## Decision
- **Engine:** transcribe.cpp 0.6.0 (MIT), its published library, loaded at run time by a process of its own:
  the daemon's own program with the hidden word `voice-helper`. It has a memory cap, is supervised, and ends
  two minutes after the last word. A fault in the library ends that process and not the daemon.
- **Model:** Parakeet Unified is the usual one; Moonshine, Nemotron (32 languages) and any `.gguf` file of
  one's own by its path are choices.
- **Live words:** the recogniser takes the project's names only when it hears a whole piece. So the piece
  that one speaks now is heard anew about four times a second, and settled at a pause, or sooner when it
  grows long. That is quick enough because a piece takes tens of milliseconds.
- **Clean-up is by rule, not by a model:** fillers, corrections ("no wait", "I mean"), spoken paths, line
  numbers and endings, terms of the trade. Names of files come from the index; classes and methods are asked
  of it. A file that is named goes along with the message, with its lines.
- **Reading aloud:** Phonon 31M (Apache 2.0) with `ptts` 0.10.2, one supervised job for each sentence, the
  next one made while one is heard. Markdown becomes sentences by rule: code, tables and long lists are
  named. It begins by a button under an answer, not by itself.
- **Fetched only after a click**, with name, size, source and licence shown; pinned to a revision and
  checked by SHA-256; removable in Settings, Voice.
- The microphone is opened by the page and closed when one ends. No sound is written to disk. The words to
  read lie in a file while they are read, since arguments are seen by other programs.

## Consequences
- A model's licence binds the person who fetches it. The one of Parakeet is NVIDIA's Open Model License:
  commercial use is allowed; the licence is linked where one downloads.
- The names help English with Parakeet only; the other models get them right after the recogniser, by
  comparison.
- macOS asks for the microphone in the name of the program that started ours, until the app is a signed
  bundle. The bundle needs the entitlement for it.
- Built for Windows and Linux too, not tried there.
