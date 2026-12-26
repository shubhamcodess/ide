# ADR-0087: `.http` files and OpenAPI descriptions become requests of the HTTP client

Status: accepted (2026-12-26)

## Context

Teams keep requests as `.http` files in their repositories, written for IntelliJ
or for the REST Client of VS Code. Both formats differ in small ways, and both
let scripts run on an answer. The IDE has a client already (ADR-0069) with
environments whose secrets lie in the keychain. Services also describe
themselves with OpenAPI, from which requests can be made.

## Decision

1. **No second client.** A request of a file is read into the same request as
   one of the window, sent by the same command, and its answer shown there.
   The window says which file it is from; changes there stay out of the file.
2. **The file is read in the window**, in a chunk that loads when such a file
   opens. The daemon colours and lists it like other configuration.
3. **Scripts are never run.** The one thing people use them for most, keeping a
   value of an answer (`client.global.set("token", response.body.token)`), is
   understood as text. So is `{{name.response.body.$.id}}` of VS Code. Every
   other script is marked as not run.
4. **Variables travel beside the request, not in it.** The daemon fills them in,
   those of the file over those of the environment. What was sent is listed with
   the names, so no value of a private environment file is kept.
5. **Environments of both kinds, one at a time:** `http-client.env.json` with its
   private file beside it, found from the folder of the file upwards, or one of
   the window. Values of the private file are not shown or copied.
6. **Values that are made up** (`{{$uuid}}`, `{{$timestamp}}`, …) are made by the
   daemon at each place, so they work in the window too.
7. **OpenAPI 3 and Swagger 2, JSON or YAML, are read by the daemon** in the order
   they are written, with `$ref` into the same file and files beside it. A
   `$ref` to a web address is not followed: nothing is loaded from outside.
   Bodies come from examples, else they are made from the schema.
8. **A request goes to the application of the folder** when it runs, else to the
   first server of the description, else to this computer.

## Consequences

- Tests in scripts, `import` and `run`, GraphQL, WebSocket and gRPC requests are
  marked as not supported.
- Cookies are not carried from one answer to the next request.
- Values kept from answers last until the window closes.
- `getrandom`, `time` and `yaml-rust2` are used by one more crate; nothing is new.
