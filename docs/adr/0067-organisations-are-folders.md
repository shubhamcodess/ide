# ADR-0067: An organisation is a folder with projects in it

Status: accepted (2026-12-24). Adds to ADR-0009, whose workspaces stay.

## Context

Making a workspace gave an empty name whose folder was hidden in the app's
data. The only way in for a project was the GitHub list, and code already on
the computer could not be put there. Opening a folder did something else
again. Nothing on screen explained either.

## Decision

- **An organisation is an ordinary folder; the projects are the folders in
  it.** Nothing is written into it to mark it. The file manager, the terminal
  and other editors see the same thing.
- **Opening a folder looks inside first** (`folder.look`, two levels, by
  `.git` and build files). One project opens as one, a folder of projects as
  an organisation. A folder that holds several such folders asks once: each on
  its own, or all as one.
- **A new organisation is a name and a place** (`folder.make`). A folder that
  is there already is said to be and is opened as it is.
- **Projects come in three ways**: cloned from an address (`project.clone`),
  ticked in the GitHub list, or moved from elsewhere on the computer
  (`project.move`). Clones are full, ordinary ones, use the keys of the app,
  and go on while the person works. A move never copies or overwrites, can be
  taken back, and is refused for a repository that shares worktrees, as Git
  keeps full paths on both sides.
- **Folders opened before** are remembered on the client and offered again.
- **The daemon's workspaces keep working**: several branches of one repository
  side by side need them. They are not made from the start page any more, and
  an empty one can be deleted (`workspace.remove`).
- **What belongs to the folder before does not stay on screen** when another
  one is opened: repository, branch and run setting.

## Consequences

Removing an organisation from the app never removes files. A project deeper
than two levels is still searched and run, but not listed on Home. Clones have
no progress in percent and cannot be stopped half way yet.
