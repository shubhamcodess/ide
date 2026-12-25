# ADR-0071: Where a start value comes from

Status: accepted (2026-12-25). Changes the order of layers of ADR-0024.

## Context

A service gets its variables and properties from several places. ADR-0024
put them in layers, but the answer only named the layers a value replaced,
not what they had said. Several repositories in one folder had nowhere to
share a value. Secrets were always laid on top, so a group could not replace
a secret of a run setting, and one that was replaced anyway still had to be
in the keychain. A `-Dname=value` among the JVM options was no property to
the IDE: a built-in default stood after it on the command line and won.

## Decision

- **The order**, the weakest first: built-in defaults, shared values of a
  folder (the outermost first), the run setting, the workspace, the group,
  what the run manager sets (ports, Kafka isolation), what is given for one
  start. For Spring Boot its `--name=value` arguments are shown above all, as
  Spring itself orders them.
- **A folder can share values**: a layer named by the whole path of a folder,
  for every application whose repository is in it. It stands below the run
  setting, since it is the general case; a group stands above, since it is
  how services are made to fit together.
- **A secret belongs to the layer that names it**, and every layer can have
  secrets. The layers hold the key; the value is read from the keychain at
  the launch, and only for a secret that was not replaced.
- **`-D` options are properties** of the run setting.
- **The answer has the whole chain**: value, layer, which folder or group,
  and what was replaced. A secret has no value in it. For a running service
  it also names what is not as it was at the start.
- **A start can be for a group** (`group`): one service of it, started alone
  from the group's page or run again, keeps the group's values.

## Consequences

- A property that a run setting has as an option and a group sets otherwise
  now has the group's value.
- Values from files of the application itself (`application.yml`) are not in
  this list: only the running application knows what it made of them, and
  the Run window shows that (D-220).
- Shared values of a folder are of this computer, as run settings are.
- Tests do not get shared values.
