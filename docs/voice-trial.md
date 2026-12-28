# The voice trial

A small trial of steering the window by voice (northstar U7m, D-417 to D-419), on the branch
`voice-steering-trial`. It is there to decide whether this is worth building, and is not finished work.

## Try it in the app

```sh
git fetch && git checkout voice-steering-trial
cargo build --release -p daemon
cargo run --release -p daemon -- --home .dev-home     # leave it running
cd app/ui && npm install && npm run dev               # then open http://localhost:5174 in Chrome
```

Press Ctrl Cmd S (elsewhere Ctrl Alt Shift S), or hold it while you speak. A bar opens above the status line: whether
it listens, the words it hears, and what it did. The first time it offers the speech model, 480 MB, if the app
has not fetched it yet. Then say, with a short pause after each:

> Open the files panel. Scroll. Go to the microservices folder. Expand it. Open order service. Go to line 30.
> Open the agent panel. Click the mic. *(your message)* Stop. Send.

Use names of your own project. *Send* really sends the message to your agent.

| Say | It does |
|---|---|
| open or close the files, terminal, problems, structure, changes, … panel | shows or hides it |
| scroll down, up a little, to the bottom; scroll the files down | scrolls where you were last, or there |
| go to, expand, collapse the … folder; expand it | in the file tree, that folder alone |
| open order service; open this Java file; … in the billing folder | opens the file |
| go to line 30; go back; go forward; undo that | moves |
| number two | picks where several fit |
| search for refund | opens the search |
| open the agent panel; click the mic; stop; send | the agent |
| stop listening, or Escape | ends it |

- While the bar says *Steering*, words are orders. While it says *Writing*, they go into the message, and only
  *stop* or *send* said alone after a pause is an order.
- A sentence with one step that fits no rule does nothing. The bar says which part it did not understand.
- *Send* counts only for the message just written by voice, unchanged, and only said on its own.
- Nothing here deletes, runs, commits or pushes.

## The test that decides: 60 orders in your voice

```sh
cd app/ui
npm run trial:record     # open the address it prints; Space starts and ends each line
npm run trial:score      # asks before it fetches Canary-Qwen (1.74 GB) and Qwen3-ASR (1.32 GB)
```

Reading takes one pass; the same recording goes through Parakeet Unified, Canary-Qwen 2.5B and Qwen3-ASR 1.7B.
Record again with *noisy*, and with a second person's name, as the plan asks for. `--models parakeet` tries one model
only. Node.js 22 or newer is needed.

It counts right, wrong and not understood, the time from the last word to the action, and lists word for word what
was done wrongly and what no rule understood. It passes as the plan says: 95 % right, less than 1 % wrong (with 60
orders: none), half done within 0.5 s and 95 % within 1 s, nothing sent by mistake.

Recordings, results and the two large models lie in `.trial/`, which Git ignores. Delete the folder to be rid of them.

## What is not known

- No speech model ran and no voice was heard while this was built. The browser test types the words.
- The 60 orders and the rules were written by the same hand, so that the rules fit the orders as written shows
  nothing about how well they will be heard, nor about other ways to say the same.
- The times of the scorer are the sound's own clock plus what the model really took, not a stopwatch at the window.
- Parakeet and Qwen3-ASR are told the project's names; the engine has no way to tell Canary-Qwen any.
- Whether engine 0.6.0 loads the two larger models on this Mac is what its pages say; it was not tried.
- Classes are found by the name of their file. A second class in the same file is not found by voice.
