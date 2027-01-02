# 0146 — Updates: one click, our own signature, no server

Date: 2027-01-02. Status: accepted.

## Context

The beta comes from our own website for macOS, Windows and Linux, without an Apple developer
account (D-463), and is to be kept up to date by one click (D-464). There is no server of ours
that runs. The app is two programs, the window and the daemon, which must always be of one
version.

## Decision

- **Tauri's updater** (`tauri-plugin-updater`) gets and replaces the app. We do not write
  that part: swapping an app in place on three systems is where such code goes wrong.
- **Lists are plain files**, `stable.json` and `beta.json`, at one address. Any place that
  serves files will do.
- **The window program decides, not the page.** The page can ask for three things: look, get,
  put in place. The address, the public keys and the settings (`updates.mode`, `channel`,
  `hold`, `address`) are read in the program, with the organisation's locks. No command takes
  an address or a key.
- **The signature cannot be switched off.** It covers the file and the version it was made
  for (`requireSignedVersion`), so an old package cannot be offered as a new one. Older
  versions are refused. The address must be https. A company's own address serves the same
  files: they still need our signature.
- **Two public keys** are in the program, the one in use and a spare. The one whose number is
  in the signature is used. So the first can be given up without losing installed apps.
- **Got first, put later.** The file is downloaded and checked while one works on. Only then is
  the daemon asked to end, and the app is replaced once it has: on Windows a running program
  cannot be replaced. When the daemon does not end or the replacing fails, the old version
  goes on, and says why.
- **One click, unless something would be lost.** With an agent or an application at work, or
  files that are not saved, the panel names them and waits for a second click. Also when the
  panel was closed during the download.
- **Settings are copied** before another version than the last one reads them
  (`backups/settings-before-<version>`, the last three). The ledger is only added to.
- **The daemon is packaged beside the window program** (Tauri's `externalBin`), where the
  window already looks for it.
- `app/shell-tauri/release.mjs` makes the packages of the system it runs on, and the lists.
  It refuses without a key to sign with, and when the program would know no address or key.

## Consequences

- Whoever has the private key can send code to everybody, and without it nobody can be
  updated. It is the product owner's, with a password, and kept in two places.
- Until `UPDATE_ADDRESS` and `UPDATE_KEY` in `core-product` are set, a build says that it
  looks for no updates.
- A copy that cannot replace itself says so and links to the website: one that was not put
  into *Applications*, a `.deb` or `.rpm`, one built by hand.
- The download is held in memory until it is put in place.
- A new version that does not start says so in a window of the system, with the address of
  earlier versions. It does not go back by itself.
