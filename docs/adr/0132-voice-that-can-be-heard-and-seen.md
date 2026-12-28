# 0132. Voice that can be heard and seen

Status: accepted, 2026-12-28. Builds on ADR-0128 (voice on this computer).

## Why

Nothing said that the microphone was open or closed but a small sign, and words that may still change looked like
words that were typed.

## What

- **Four short sounds:** the microphone opens (up) or closes (down), reading aloud begins or stops, those two lower and
  softer. They are made by the window as they are played: no files, no dependency, no work for the daemon. One switch
  in *Settings, Voice* turns them off.
- **Words still being heard are dull and slanted** in the box. They stand upright once they are settled.
- **A waveform at the foot of the box** moves with the voice as long as the microphone is open. Lines that stay flat
  say that nothing is heard. With reduced motion it holds still.

## Limits

A window may begin a sound only after a click or key, so the sound is made ready with that one. The sounds and the
waveform were tried with a made-up microphone, not with a real one.
