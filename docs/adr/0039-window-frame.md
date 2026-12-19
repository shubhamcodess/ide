# ADR-0039: The window frame per platform

- Status: Accepted
- Date: 2026-12-19
- Principles: 9 (seamless product feel)
- Decision: D-133

## Context

With the system title bar the window looked like a browser tab with the app
below it. The product owner asked for a native bar, as IntelliJ has, and for
it to follow each platform (where the window buttons sit, which there are),
with no platform numbers fixed in the UI.

## Decision

The app draws one top bar on every platform. The desktop shell describes the
frame (`app/shell-tauri/src/frame.rs`) and hands it to the page before any
script runs as `window.__SHELL__.frame`: who draws the window buttons, which
buttons on which side, their width, the room the bar keeps free on each side,
and the bar's height. The page sets CSS variables from it and draws buttons
only when told to.

- **macOS:** overlay title bar; the system's traffic lights are placed inside
  the bar (title hidden) and the bar keeps room for them, sized from AppKit's
  standard button metrics. Reading the real button frames would need `unsafe`
  AppKit calls, which the workspace denies.
- **Windows:** no system frame; the app draws minimise, maximise (restore when
  maximised) and close at the right at the system's caption width, close red
  on hover; the window keeps its shadow.
- **Linux:** no system frame; the app draws the buttons GNOME's
  `button-layout` asks for on the side it asks for, else minimise, maximise,
  close at the right.

The bar's empty areas drag the window and a double-click maximises (zooms on
macOS). The frame logic is plain Rust taking the platform as input, so all
three are unit-tested on any machine; in development `?shell=<json>` previews
another platform's frame in the browser.

## Consequences

- One look on every platform, with the window buttons where each platform's
  users expect them.
- Windows loses the snap-layout flyout on the maximise button (an app-drawn
  button); restoring it needs a non-client hit test, later.
- KDE and other desktops without GNOME's setting fall back to the right side.
- Not run on Windows or Linux yet (only macOS here); their builds are not
  compiled on this machine.
