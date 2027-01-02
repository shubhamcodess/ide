# 0148 — Own keys and own models through Copilot

Date: 2027-01-02. Status: accepted. Adds to ADR-0093 (accounts) and ADR-0097 (several of them).

## Context

People have keys of model providers, or models on their own computer, and want to work with
them as they do with a subscription, several side by side (D-334, D-446, D-465). GitHub's
Copilot program can ask other providers: with a file named by `COPILOT_PROVIDERS_CONFIG`. We
have that program already, it speaks ACP, asks before it acts and takes our tools and hooks.
GitHub's SDK for Copilot drives the same program with the same file; over ACP we need neither
the SDK nor a second way of holding sessions.

An agent runs commands. What its program is given in a file, in its environment or by a command
that prints it, those commands can read too. So the key may not be given to the program.

What was tried with the program 1.0.129 and made-up servers, and decided the form:

- With `--acp` it takes the file. It reads it once, as it starts; later it can be deleted, and
  later changes count for nothing. So a word in it is for the whole process.
- Without `--model` the first question fails: it looks for a sign-in at GitHub.
- In its offline mode there are no web tools, and no request went to GitHub.
- It says that a turn ended well also where its model gave no answer, and writes the error into
  the text, with names of variables and addresses that the person never saw.
- 1.0.109, 1.0.119 and 1.0.129 work. Older ones were not tried.

## Decision

- **A connection is a thing of its own**, `ai.connections.<id>`: kind, address, models with what
  they can read, `only_in`, limits. An account of kind `copilot` names one by `connection`, and
  then has a home of its own. Others may name one later.
- **The key lies in the keychain** under `ai-key/<id>`, together with the server it was given for.
  If the address in the settings is another one, the key does not go there and the person is
  asked to put it in again: settings are a file, and an agent's command could change a line in it.
- **A relay in the daemon** listens on `127.0.0.1`, at a port by chance, from the first session
  that needs it to the last. The program gets its address and a random word of 32 bytes. The relay
  knows words by their sum only. It lets through questions to the connection's own models, at the
  paths for that, asks the connection's address and nobody else, and follows no redirect. Settings
  are read for each question, so a changed key, a taken-out connection and a rule of the
  organisation count at once. Requests with an `Origin`, or for another host, are refused. What is
  said is neither kept nor logged, and what the program tells GitHub about a session is not passed on.
- **A process for each session.** As a word is for a process, each session over a connection has
  its own (about 110 MB here), and its word ends with it. The app's own small questions (commit
  messages, a line in the terminal, suggestions) share one process that only reads. Accounts at
  GitHub stay as they were.
- **The start:** a home of its own, `COPILOT_OFFLINE`, the file with mode 0600 that is deleted
  once the first session is open; variables of providers, of a sign-in at GitHub and well-known
  names of keys from the person's shell are blanked. An older program of the person's is told so.
- **Never another model by itself.** A model that is gone, or that may not be used, is said, and
  the person chooses. *Auto* is not offered: it leads to GitHub. Small questions go to the
  account's usual model unless another one is set for them, not to "the quickest".
- **Trouble is said in our words**, each with what to do. Where asking again cannot help, the relay
  answers with the one status that the program does not try again on (402), and our sentence in it.
- **What is used is counted by the relay** as the provider tells it, and guessed from the length
  where it does not (also for an answer that was stopped). Money is shown only with a price that
  the person typed in. A limit for the day stops before the next question; a turn under way ends.
  One is for a connection, one for all that lead elsewhere together.
- **On this computer only** (`ai.here_only`: all, or folders and owners) is held twice: no account
  that leads elsewhere starts there, and the relay refuses. GitHub's suggestions and MCP servers of
  others are off there. Another agent's mark *on this computer* is the person's word; where the
  organisation locked the setting, only the organisation's own mark counts. Models that Ollama has in
  its cloud count as elsewhere.
- **Rules of an organisation** (each a setting that can be locked): `ai.own.allowed`, `ai.own.kinds`,
  `ai.own.addresses`, `ai.own.models`, `ai.own.tokens_a_day`, connections of its own without a key.
  One that is written wrong lets through nothing. Where `ai.providers.allowed` is set, `copilot` in
  it means GitHub's; own connections need the word `own` or the account's id.
- **Plain `http`** only to this computer. A model server in the office network needs `https`.

## Consequences

- `mod-ai` may reach any address now (its permission `network`), since the person names them; the
  downloads of agents keep their own short list.
- The key is in no file, log, environment or process list; tests look for it. **But** a program that
  runs as the person can ask the system's keychain itself on Linux and Windows; macOS asks the
  person first, unless the person allowed that program. This holds for every key the IDE keeps.
- Commands in such a session do not see `OPENAI_API_KEY` and the like from the person's shell.
- A session over a connection knows nothing of GitHub's own MCP server, its code search or its cloud
  agent. The IDE's tools for GitHub work.
- When a provider says nothing and the person stops, the question ends there with its next byte.
- Rules hold in the daemon. Somebody who changes the program, or asks a provider with another
  program, is not stopped by them.
- Not tried: real providers, a real Ollama or LM Studio, macOS and Windows.
