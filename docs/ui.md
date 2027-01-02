# UI design guide

The single reference for how the IDE looks, reads and moves. Every UI change follows it;
reviews check it (section 12). Layout *behaviour* (views, stacks, arrangements, Lens,
scopes) is in ADR-0032 and northstar §24; this file is about the *look*.

Status: v1.3 · 2026-12-18 · replaces the first look-and-feel spike, which was rejected as
generic. Base reference: the product owner's "Delivery Desk" skeleton prototype (boxy,
dense, one accent, semantic colour), minus the parts that break the bans below.

---

## 1. Character

An instrument, not a website. Five words decide every argument:

- **Square.** Edges are straight. Containers have no radius; controls have 2 px at most.
- **Dense.** Developers want information, not air. Rows are 24–28 px; chrome stays thin.
- **Quiet.** Neutral surfaces, one accent, colour only when it means something.
- **Tools have a home** (D-249). An icon at the edge is a group, its tools are tabs. A new tool joins
  a group in `core/tools.ts`; it never gets an icon at the edge by itself. A new command gets its place
  in `core/menus.ts`, or its test fails.
- **A mode has a bar** (D-253). While the open folder is a review, one bar under the top bar holds the way
  back and what is done with the review as a whole. Its sheets open under their buttons. Panels hold lists,
  not the main action.
- **One group, one panel** (D-252). All tools of a group open in the same place; what is wide and what
  is narrow are never one group.
- **Double-click a tab** and its place has the window; again, and all is as before.
- **Flush.** One grid. Panels meet on 1 px lines; nothing floats, nothing casts a shadow.
- **Fast.** Nothing animates for show. State changes are instant or ≤ 120 ms colour fades.

## 2. Bans (no AI markers)

These are refused in code review. Sources: Hallmark, Pixelslop, Impeccable (section 13), and
the product owner's own list.

**Decoration**
- No sparkle, star, magic-wand, robot or "AI" glyphs anywhere, including for the agent.
- No gradients (backgrounds, text, borders, brand mark, buttons, halos) but the one of the top bar (§5a).
- No glow, no coloured shadows, no soft spotlight or radial wash behind content.
- No backdrop blur but behind what floats (§5a). Scrims are a flat colour.
- No decorative grid, dot or stripe (hatch) backgrounds.
- No emoji or Unicode glyphs used as icons. One icon set (section 8).
- No orbs, blobs, avatars-with-rings, or icons sitting in coloured tiles or circles.

**Shapes and surfaces**
- No corners rounder than the tokens of §5; no pill shapes, no circles except where a circle *is* the
  meaning (a breakpoint, a radio).
- No accent stripe down one side of a box, row, selected line or the tool in front in the dock. Selection is a background (product owner, 2026-12-19).
- No icon off-centre in its button: icon-only buttons use `.icon-btn`, or set `padding: 0` with grid centring (the browser's default button padding pushes a small icon aside). The smoke test checks every visible one.
- No wavy (squiggly) underline for problems. A problem is a wash of its colour over the exact range (danger, amber, neutral for unresolved or not indexed), never an underline (only the contrast theme adds one); details on hover (product owner, 2026-12-19, kept on 2026-12-27). No coloured strip with writing beside the code. While one types, nothing is marked wrong on that line until the keys rest and no list is open. What marks problems is looked at in WebKit too: the app on macOS draws with it.
- No dots or shapes in the gutter for problems: that place means breakpoints, run icons, inheritance arrows and changes. Its columns keep their width, so nothing moves when marks arrive. A problem colours its line number (errors also bold) and its word; the message for the cursor's line stands beside it as quiet grey words, no box and no red writing, only its small sign coloured; a click opens the card with its fixes. It gives way to suggested code. *Settings, Editor* puts it in the bottom bar instead, or leaves it to the hover. One note beside a line, never two: a problem before the author. A long message is said in fewer words and wraps over the empty space beside the code; it covers no code and moves no line, and a click opens the card with all of it. Without room for most of it, only its sign shows. Usage counts (`3 usages`) stand in the authors' row after the author, else at the line's end before the note; faint, never moving code, and silent where zero would mislead (tests, endpoints, overrides).
- No browser-like window chrome: on macOS the traffic lights sit in the app's own top bar, never above it in a separate title strip.
- No floating cards with gaps and shadows; no cards inside cards; no card per item.
- No hard offset ("neo-brutalist") shadows. No shadows at all except one for overlays.
- No 1 px hairline combined with a wide soft shadow, except on overlays (§9a).

**Status and motion**
- No pulsing, blinking, bouncing or looping animation. A status never moves on its own.
  One exception, asked for by the product owner (2026-12-28): our own sign of an agent at work
  (`atWork.tsx`), a caret between two brackets that does what the agent does. It stands once,
  at the end of the running answer, and nowhere else; it moves only by transform and opacity
  and stands still with reduced motion.
- No decorative status dots or "live" dots. State is a word, coloured when it matters
  (`running`, `failed`, `frozen`). A coloured glyph is allowed only where a glyph *is* the
  state in a dense column (test pass/fail), and it is square.
- No chip soup: a row carries at most one chip, and only for a real state or count.
- No spring, bounce or overshoot easing. No entrance animations.

**Type and copy**
- No uppercase, letter-spaced "eyebrow" labels above headings. Section labels are sentence
  case.
- No monospace as a "technical" costume. Mono is for code, paths, ids, numbers in columns,
  keys and terminal output only.
- No italic headings. No gradient or oversized display text.
- No marketing words: magic, supercharge, seamless, AI-powered, smart, effortless,
  unleash, revolutionary. No exclamation marks. No invented metrics.
- No hero-metric tiles (big number, tiny label, row of stats).
- Not every button is primary: at most one primary action per region.

## 3. The agent without AI markers

The agent is a participant, like a colleague in a shared editor (ADR-0032). It is shown the
way a person would be, never as magic:

- It is named in text: `agent:copilot`, or the session title. Agents in general
  have the *agent* glyph of the icon set: a cube in a cube, a tesseract (people keep the head-and-shoulders
  outline). One account shows the mark of its program, small and still, wherever it is named: it says
  whose agent it is, nothing more (D-290). A program without a mark gets the glyph.
- It owns one semantic colour, `--c-agent`, used only for its marks:
  - its caret, with a square name tag (`agent`) like any collaborator's cursor;
  - its pending edits: a background tint on the lines and the line numbers in agent colour.
    No stripe, no border;
  - the bar above a pending block: a plain row of 26 px with a 1 px agent-coloured top and
    bottom line, its name, the lines from before on a click, and *Undo* / *Keep*;
  - the state word in its trail (`editing`, `waiting for you`, `accepted`).
- Its work is never celebrated: no "thinking…" shimmer, no typing dots, no progress glow.
  Progress is a step list and a counter.
- **A session is a conversation** (ADR-0096). The person's words: a box at the right, 10 px corners,
  as wide as they are. The agent's words: plain text, 13 px at 1.62, nothing around them, code in a
  frame with its language and *Copy*. A step: one 26 px line in the second text colour with the sign of
  its kind; quiet ones in a row are one line. Only a change has a frame: its file, `+` and `−`.
- **Back and Forward** stand first in the top bar with their keys (the keys go below 1300 px). They lead through
  files, tabs, sessions and the pages of the agents alike; a panel at the side is no place of its own.
- **The top bar** is two sides with the same share of the width and the search between them; nothing in it is placed
  freely, so nothing can lie on something else. A smaller window drops, in this order: the keys of Back and Forward,
  the repository beside the branch, the words of the search, Back and Forward. Names are cut before any button goes.
- **Edges that are dragged** select no words, and a talk keeps the text one reads at its place while its width changes.
- **Branches** are one list: *Local* and each server as places, `/` in names as folders, closed at first when there are
  many. Typing looks through all of them by any words of the name. *Fetch all* stands beside its title.
  Choosing one opens all that can be done with it beside the row, *Check out* first and chosen already, so Enter twice
  goes there; ⌘ or Ctrl with Enter or a click does it at once. → opens and ← closes the menu; the list stays until
  something is chosen. The Git panel has the same menu.
- **Context of a session** is one bar of all it can hold and a line for each part, the largest first: sign, name,
  tokens, share. A kind keeps its colour (MCP tools, messages, system tools, system prompt), the rest is grey. When it
  is compacted is chosen there. What is only available stands apart and has no share.
- **Panels of agents** are one hairline box in the talk with parts of the app. States differ in shape, not only in
  colour; a chart has at most five series in fixed colours, one axis from zero, and can be read as a table.
- **Steps of an agent** are one line: what it was for in the agent's words, else the command without its `cd`. The
  end of the line says what went wrong, how much came out and how long it took. Open, its parts hang on a hairline:
  command, input, result, each to copy. Steps of a helper stand inside the helper.
- **Tables in answers** give each column room for a few words and scroll sideways when they are wider than the talk.
- **Up and Down in the message box** lead through earlier messages of the session, as in a terminal; in words
  of one's own the cursor moves first. The draft comes back at the end.
- **Skills that are always on** stand as words beside *Skills* in the message box, in the accent colour, with a
  cross that takes them off for the session.
- **No empty middle beside the agents**: with no file open a tool (Files, Changes) stands beside the conversation
  alone, at a width of its own that is remembered, and the conversation has the rest. `−` above the open files
  puts them away with their tabs; opening a file, or the button on the panel, brings them back. With neither a
  file nor a tool the agents have the whole window. Without the agents the empty middle says what to do next.
- **Room for the code**: as code or a tool comes beside the full-screen agents, the list of sessions folds
  away. It returns with the full screen, or by its button.
- **The list of sessions**: the mark of the agent, the title, and at the right how old it is, with a sign only
  when there is something to say (accent: something to look at; red: failed; ring: at work; words: it asks).
  Rows are 6 px taller than other rows; *Lines close together* takes that away. Parts: *Asks you*, *At work*,
  *Pinned*, the person's own groups (a folder), then by day, project or agent. A branch is indented 18 px below
  the session it came from, which folds with a chevron after its title.
- **Two sessions** stand side by side (one below the other in a narrow window). The one that is not worked in
  has its title in the second text colour; no frame, no stripe.
- **What is used of a plan** is a ring around the mark of the agent one works with, in the status line:
  accent, warning from 80 %, red at 100 %. The words are in its title and behind the click.
- **The shelf** over the field holds the tasks (a ring for the one at work, a green check for done) and the
  changed files. **The field** is one box: words, then a row with *add*, the choices as quiet words
  (`Select quiet`), and one filled button that sends or stops.
- **A question stands above the field** where one types, with the agent's own answers as buttons.
- **A swarm stands above the field too** (ADR-0115, ADR-0116): first its plan, each part with its account
  and model, its check and a way to leave it out, and one line for who reviews; then one line for each part
  with its state in a word, what one does next as a button, the rest behind the dots. Its copies of the
  project are not listed among the changes, and a part that is done tells it there, not in a notice.
  What was tried together is the last line, under a rule (ADR-0117).
- **For whom something is** (skills, MCP servers, instructions, hooks; ADR-0129) is chosen with `Whom`
  only: where, then a box for each kind of agent, and behind it one for each account when there are several. The last
  box cannot be cleared. In a row it is said in words (*Only GitHub Copilot*), and nothing is said when it is
  everyone. The settings icon of a page opens the settings of that page.
- **Pages of things for the agents** (MCP servers, skills, instructions, hooks) are one column, `.things-page`: search,
  notes and groups begin and end at the same line, and the sign of a row stands under the title of its group.
  The things themselves are on the page, the settings hold only the rules for them (D-389).
- **What the IDE brings** stands on those pages in a group of its own, *From the IDE*, after one's own (`ReadyGroup`,
  ADR-0133): a switch at the right, a click opens what it does, what it costs, its words and for whom. It has no
  menu to delete it.
- **An agent plugin** (ADR-0135) is read whole before it can be added: hooks and servers with their commands first,
  then skills and words, what is not used here, and its files. The button says *Add it*; no switch is shown before. On
  the other pages its parts stand in a group *From the plugin …*, with the sign of a plugin.
  An update (ADR-0136) starts with *What changes*: parts by *New*, *Changed*, *Gone*, then the old and new lines of a
  file above the file. The values it asks for are a form in its details; a secret is never shown again.
- **What is heard or seen while one talks** (ADR-0132): words that may still change are dull and slanted; a waveform
  at the foot of the box shows that the microphone is open: grey, it stands still and rises in place with the voice,
  dots in silence, never in the accent colour (D-403); a short tone marks open, closed, begins and stops. No
  other part of the app makes a sound unless the person chose it.
- **An agent that brings something to keep** asks where it goes, one button for each place, what it named first; the
  short card of a session shows *Look at it* in place of the buttons, so that all of it is read first (D-388).
- **Memory** (ADR-0144) is a page like the others, its rows the words of the notes, with where each holds and from whom
  below. What the app is unsure of stands apart with *Keep* and *Don't keep*. Where a note holds is asked in one quiet
  line above the message box, a small button for each place, none of them primary: nobody waits for it. The word
  *memory* means this; how full a session is, is its *context*. A note whose class is gone stands apart too, with what
  is gone; *Put it into the project, for the team…* shows the change of the file before it is made.
- **Past sessions** (ADR-0145): below the names that the search of the session list finds stand the places where the
  words were said, under *Said in a session*: what the person said, when, and two lines of what came of it. A click goes
  there. A way back in an answer looks like any link. *Go on with another agent…* opens a new session that is not sent
  yet: the work so far is a piece in the box like any other, to be read or left out.
- **Wildcards** (`core/wild.ts`, `Wild` in the index): `*` for any letters, `?` for one, in every search for names and
  every filter of a list, whatever the case. A new filter uses `has` in place of `includes`. The search for text in
  files takes them as they are written; it has regular expressions.
- **Another organisation** (`goesAlong` in `core/layout.ts`): what belongs to the open folder changes in one step with
  it. An answer that was asked for the folder before is dropped, never shown.
- **A long pasted text** in the box of an agent is a piece with its number of lines, not words in the box.
- **A page of what one can add** (MCP servers, skills, agent plugins, D-348) is made of the parts in
  `things.tsx`: groups in the look of Settings, first *Added by you* with the one button to add at its
  right, then what comes with the settings, then a group for each other tool it was found in, with its mark.
  A row has a sign for its state, name and kind, below them the state in words and where it is; at the
  right what one does with it, the switch, the dots. Rows are keyed (`Rows`): a list that is read again
  never rebuilds the row under the pointer.
- **A limit that is near** is a strip on top of the box, on the same surface as the line below it (D-344):
  only what the account's own program tells, with its own page as the button, and a way to close it.
- **Talk in the code** is the same card as a comment (`.talk-card`), below the lines it is about.
- **The halves** (ADR-0098): agents and code stand side by side, each put away by its own button in the
  title bar, never by one beside the conversation. The list of sessions has the surface of the panels, the
  conversation that of the editor. Without the code the conversation keeps a readable width in the middle.
- **The start** stands in the middle: one line, the box, the line of quiet words, then the live sessions as
  cards of one height. A card has one primary button at most, and only when it asks.
- **The box holds words**, files and *send*. What is chosen stands in the line below it.
- **Things in a conversation are chips** (ADR-0099): 24 px, the icon of their kind, the name, lines in the
  second colour; a click opens them. One that is only offered has a dashed edge and a plus. No path stands
  in the words.
- **What can be done with words** stands below them as icon buttons: the person's appear on hover or focus,
  those of the last answer stay. A selection in the conversation brings a small bar with *Add to chat* and *Copy*.
- **The box one writes in** is one frame of two parts. In the box, below the words: what is added and
  what the agent does and may do at the left; at the right one button for its model, with effort,
  context size and the like in the same sheet and in quiet words beside its name, then send. In the
  strip joined to it below: whom one talks to, where it works, and how full its context is. A mode that
  asks nothing any more wears the warning colour. When narrow it gives up, in this order: the
  words beside the model, arrows and the word of the permissions, the name of the agent; never a row.
- **What a session changed** is a card of the same look over the box. One file is one row with *Undo* and
  *Keep* in words; several have a line above with *Undo all* and *Keep all*, and each its two signs, always
  in sight: what decides over a file never waits for the pointer. New and deleted are said in a word.
- **Changes** has one head for each project: name, the one next step with the server as a button, more behind
  the dots; below, branch and where it stands in words. The project one is in is tinted. The commit box is one
  frame like the agents' box, with project and branch in the strip below and a line above that says what to do
  from here. Pull requests opened to read are a group of their own at the end.
- **How much is used** is a thin bar in the status line and a ring with its number below the box: accent, from 80 % warning,
  red when it is gone, always with its number in words on a click, one tab for each account. No figure when the program tells none.

## 4. Colour

One seed colour builds the whole theme (`app/ui/src/kit/theme.ts`, OKLCH, so every seed gets
the same contrast). The seed is the **accent**, and its hue also tints every neutral surface
and line at low chroma (seed chroma × 0.12, capped at 0.012 dark and 0.010 light), so the
whole window shifts with it while staying calm; a grey seed gives plain greys. Lightness steps are fixed:

| Role | Dark (graphite) | Light (paper and ink) |
|---|---|---|
| Neutral hue / chroma | seed hue / ≤ 0.012 | seed hue / ≤ 0.010 |
| `canvas` (editor, work area) | L 0.155 | L 0.975 |
| `panel` (chrome: rail, tabs, tray, status) | L 0.185 | L 0.945 |
| `raised` (headers, menus, summon) | L 0.215 | L 0.99 |
| `control` / `control-hover` / `control-active` | L 0.235 / 0.27 / 0.31 | L 0.915 / 0.885 / 0.855 |
| `line` / `line-strong` | L 0.265 / 0.36 | L 0.86 / 0.74 |
| `fg` / `fg-2` / `fg-3` | L 0.91 / 0.72 / 0.56 | L 0.22 / 0.42 / 0.56 |
| `accent` | L 0.80, chroma ≤ 0.15 | L 0.55, chroma ≤ 0.15 |
| `agent` | seed hue + 200°, L as accent, chroma 0.10 | same rule |
| `ok` / `warn` / `danger` / `info` | fixed hues 150 / 65 / 25 / 210 | same rule, light L |

- Default seed: Harbor, a calm slate blue `#7f9cc0`. Amber, moss, orange, brick and bone
  are presets; any hex works.
- Theme, accent and density are chosen in the command palette (`Preferences: Colour theme`,
  `Preferences: Accent colour from hex`, `Preferences: Density`) with live preview; Esc
  restores. There is no appearance button in the window.
- Accent is for: the primary action, the focused tab, selection, focus rings, the active
  item's text or icon. Never for decoration or large fills.
- `*-soft` variants (12–16 % alpha) are for selection and state backgrounds only.
- Text contrast: body ≥ 4.5:1, secondary ≥ 3:1 on its surface. `fg-3` is never used for
  text a person must read to act.
- Syntax colours rotate from the seed at fixed offsets, with chroma ≤ 0.11 so code stays calm.
- High contrast: near-black surfaces, white lines and text, strong soft fills (`theme.ts`
  `CONTRAST`); *Match system* follows the OS contrast setting.

## 5. Shape, lines, elevation

- Stacks and panels meet on lines and have no radius. `--radius` 6 px for boxes inside them.
- `--radius-control` 4 px for buttons, inputs, chips, kbd; `--radius-item` 4 px for rows and tabs;
  `--radius-overlay` 8 px for what floats. One token each, in `tokens.css` (product owner,
  2026-12-26).
- Lines are 1 px `line`; `line-strong` marks the edge of the focused stack and overlays.
- Elevation is lightness (`canvas` < `panel` < `raised`), never shadow. The one exception:
  overlays get `--shadow-overlay` (§9a).

## 5a. The finish (product owner, 2026-12-26, D-251)

All of it is in `kit/finish.css`, loaded last; a view never makes its own.

- **What is chosen is one flat, calm tone** (`--glass`): grey with some of the accent, no edge, no
  shine, its text in `fg` (toned down at the product owner's word the same day: it must feel like a
  native program, not a web page). Rows, tabs, dock icons, segments and menu rows share it. What is
  pointed at gets `--glass-hover`, without an edge.
- **Rows are inset** by `--row-in` and round; the list itself stays flush.
- **What floats** lets the window behind it through a little and blurs it.
- The top bar takes a breath of the accent at its left end, the only gradient.
- High contrast and *reduce transparency* have flat colours and lines instead.

## 6. Layout

- One grid: top strip, work area, status line. The work area is the arrangement (ADR-0032):
  stacks meet flush on 1 px lines; the line between two stacks is the resize handle (with a
  6 px invisible hit area).
- Sizes (tokens): top strip 40 px, tab bar 30 px, status line 24 px, list rows 26 px,
  controls 26 px (22 px small), editor line height 1.6.
- Editor and content sit on `canvas`; chrome (rail, tab bars, tray header, status) on
  `panel`. The difference in lightness is the structure.
- Spacing scale: 2, 4, 6, 8, 12, 16, 24 px. Tight inside a group, wider between groups.
  Never the same padding everywhere.
- Alignment is to the left edge; centred text only in empty states.

## 7. Typography

- System UI font (lean rule: no web fonts). Mono: `ui-monospace, SF Mono, Cascadia Code,
  JetBrains Mono, Menlo, Consolas`.
- Scale: 10 (kbd, meta) · 11 (secondary, status) · 12 (rows, buttons) · 12.5 (body) ·
  14 (view titles) · 16 (dialog titles). Code 12 px.
- Weights: 400 body, 550 labels and buttons, 650 titles. Hierarchy comes from size and
  weight, never from colour alone.
- Numbers in tables, sizes and counters use `font-variant-numeric: tabular-nums`.
- Sentence case everywhere: titles, buttons, menu items, section labels.
- Truncate with an ellipsis; never let a button or tab label wrap.

### 7a. Documents

Markdown files, comments of the code and text from servers (`kit/doc/doc.css`).

- Text 14 px on 1.65 in the UI font, one column of 750 px in the middle; headings 25, 19, 16
  and 14, by size and weight only. In a comment 12.5 px, headings 14 at most.
- Marks (`#`, `**`, `>`) are not seen until the cursor is at them, then faint and in mono.
- Quotes and notes are a pale wash with the word and its icon in its tone; never a stripe at
  the side. Tables have lines between rows, none between columns, no box around them.
- A comment has no box and no colour of its own: the UI font tells it from code. `TODO` is
  the only word in amber. The icon that shows its source is faint until the pointer is there.

## 8. Icons

- One inline SVG set (`app/ui/src/kit/icons.tsx`), 24-unit grid, **round ends and
  corners**, stroke by size, and a soft second tone of the same colour inside (`.icon-soft`) from
  14 px on (2026-12-26). Common shapes come from `kit/shapes.ts`. 14 px in rows, 16 px in toolbars,
  20 px in the dock.
- An icon always sits next to a label, or has an `aria-label` and a tooltip.
- Icons are `fg-3`; the active item's icon takes `accent`. No coloured icon backgrounds.
- **Files and folders have icons of their own** (`kit/fileIcons.tsx`, the product owner's wish,
  2026-12-23): the shape says what it is (a cup for Java, a flask for tests), the colour its family.
  Drawn at 15 px with a 20% fill inside the shape and its outline, wherever a file is named: tree,
  tabs, search, problems, changes. Colours are `--c-kind-*`: known hues leaning to the seed, calmer
  beside a quiet accent; folders and sources take the accent. No logos of products.

## 9. Motion

- Only `background-color`, `color` and `border-color` transition, 100 ms, ease-out.
- A refresh is silent (ADR-0046): no blank panel, no "Loading…" over content that is there, no lost scroll,
  focus or press. Views read with `createRead`, rows with controls use `Rows`. What a person ticks shows at once.
- Opening a menu, the summon bar or a tool window is instant (budget ≤ 100 ms to paint).
- No loops. A caret in a terminal or editor is static unless the person is typing in it
  (then the platform's own caret is used).
- A place that an answer names, once clicked, lights up twice (0.8 s each) in the soft
  accent, over the whole width of its lines, and leaves nothing behind (D-409).

## 9a. Overlays (product owner, 2026-12-21)

What floats takes the theme's tone. Hover cards, suggestions, parameter hints,
menus, the usages popup, the palette and notices share `kit/overlays.css` and must feel like the
system's own menus, not like a web form in a box:

- One surface: `--c-overlay` (the theme's panel tone in light, raised in dark, with a trace of the
  accent; never plain white), `--radius-overlay`, a half-pixel edge with a soft shadow;
  no hard border. A 90 ms fade in, none with reduced motion.
- One row: inset 5 px, `--radius-item`, `accent-soft` when pointed at or selected.
- **No outlined buttons inside an overlay.** Choices are rows; the first shows its key. Small
  actions are quiet text in the foot that gets a fill on hover.
- Severity is its icon and colour, not the word *error*. Where something is (file, line, module)
  is quiet and at the right. Code is in the editor font with its colours.
- Keys are plain glyphs at the right, as in a native menu.

## 9b. Differences (product owner, 2026-12-21)

**Agreed by the product owner as the rule for every place a difference is shown.** Every difference uses `editor/diffKit.ts` and `kit/diff.css`: compare, refactorings, and later
agent edits and pull requests. No screen draws its own.

- Tones are the theme's: ok and danger drawn towards the accent (`--c-add`, `--c-del`). No fixed
  green or red.
- A changed line has a soft wash and its number the same tone; only the words that differ have a
  stronger one. Nothing is underlined or struck through, and there is no strip at the side.
- Code keeps its colours. Unchanged stretches fold to one quiet line. A map at the right edge shows
  where the changes are.
- A new or deleted file is one plain page that says so; never an empty half.
- In the editor the same tones mark lines beside their numbers: a slim bar for added (`--c-add`) and
  changed (accent), a notch where lines are gone. A click shows the old text and can put it back.
- What can be done to a block sits between the sides, on the block's first line: an arrow to put the
  old lines back, a tick to keep (stage) it, filled in `--c-add` once kept. Unified: the same in words
  above the block. No vertical margins on anything inside the text: lines and buttons would drift.
- Single or selected lines are staged or taken out from the right-click menu, on either side.
- Three sides (a conflict): mine left, theirs right, the result between them and level with both. An open
  clash has the warn wash, a settled one the added wash. What can be taken stands on a row above the clash,
  in all three columns, on the side it comes from.
- It is updated in place: *Keep*, *Revert* and changes from outside move only what differs, and the place
  one is reading stays.
- Its size is told at a glance: `+8 −2` and five small blocks in proportion.
- A focused text box has one quiet edge (`accent-line`), never an outline as well. Buttons and rows
  keep their visible keyboard focus.
- Checkboxes are ours everywhere, in the accent; the browser's own never show.

## 10. Components

| Component | Rules |
|---|---|
| Button | 26 px, 4 px radius, 1 px `line`, `control` fill. Variants: default, primary (accent fill, `on-accent` text, one per region), ghost (no border until hover), danger (danger text and border). `sm` 22 px. |
| Icon button | 24 px square, ghost by default; `on` state = `control-active` fill + accent icon. |
| Tab | Flush cells divided by 1 px lines. Active tab takes the content's surface (`canvas`) and loses its bottom line, so it joins the content; inactive tabs sit on `panel`. No top or bottom accent bar. A file shows its name; unsaved text an accent dot in place of the close button and the name in `fg`; a library source a lock. A comparison never passes for the file: its own two-page icon and a small tag (`vs HEAD`, a commit). Files of one name add the folder that tells them apart, in `fg-3`. A long name gives up its middle, never its ending; the tooltip has the path and the state in words. A pinned tab stands first, with a pin where the others have the close button; a click on it unpins, nothing else closes it. |
| Stack | No radius, no shadow. Focused stack: its tab bar's active tab text in `fg`, others `fg-2`; no glowing outline. |
| Row (list, tree, table) | 26 px, full width, hover `control`, selected `accent-soft` background with `fg` text. No left stripe. In the file tree tests have a 7% `ok` wash and build output a 6% `warn` wash with `fg-3` text, folder icons in the same colour; selection and hover come before both. Excluded folders have a 7% `fg-3` wash; a source folder's icon is in the accent. A name says its state by colour: errors `danger` (folders above quieter), new `ok`, changed towards the accent, a clash `danger` with `!`; what is cut is at half strength. Several rows can be chosen; the folder a dragged row would go into has an accent edge. Packages that hold only the next one share a row. Tabs of tests and build output have the same washes. A file's icon says its kind by shape, in `fg-3`. |
| Chip | 18 px, 2 px radius, 1 px line, 10.5 px text. Only for a real state or count; at most one per row. |
| Input | 26 px, `canvas` well, 1 px `line`, focus = `accent` line. |
| Search box | One frame (`.fbox`) holding the icon or a short word, the text and its own switches at the right; the frame has the one focus edge. Rarely used fields (replace, filters) open from icons below, which stay lit while a filter is set. |
| Menu | The overlay surface (§9a) with its radius and blur. Rows 26 px, selected row `accent-soft`. Never runs past the window: it opens upward, opens rightward near the left edge, or scrolls. |
| Context menu | The Menu look at the pointer. Items for what is under the pointer only, in groups split by a rule; each shows its key; items that cannot run now stay listed, disabled, with the reason on hover, so the menu keeps its shape. Destructive items last in their group, in `danger`, and undoable (trash with Restore) rather than confirmed. |
| Editor tools | Floating at the editor's top right over the code (no bar above the code): icon buttons 22 px, counts with tabular numbers, a 1 px rule between groups, `raised` at 92% with a 1 px `line`, faint (75%) until hovered or focused. File-level only; each tool says what it does and its key in its tooltip. A build file has *Load Maven changes* first: an icon when all is loaded, accent with words when it is not. |
| Choice of one | Never the system's drop-down: a button with a chevron (`views/Choice.tsx`) opening the app's menu under it; more than 14 options open the picker, which can be searched. |
| Search | One window for everything (`shell/Search.tsx`), opened by ⇧⇧ or the quiet button in the middle of the top bar: tabs All, Classes, Files, Symbols, In this file, Text, Commands; the chosen result's code beside the list, except for commands. It opens as it was left (tab, text, row, size) with the text selected; ⇥ goes to the next tab, and the keys of a tab turn to it while it is open. `>` `@` `#` `:12` work from the first letter. No dimming; a click outside closes it, unless the pin keeps it in front while one works behind it. What a command asks (a theme, a branch) is shown in place of the code; Escape leads back to the search. One click opens or does; in the tab form (*Open as a tab*) one click looks and two open. All shows a few of each and first the group with the very name typed. Commands are found by words, read `Category: Title` and show their keys. |
| Hint | Every `title` is shown by `shell/Hints.tsx` in the theme, never by the system: name, keys at the right, more below. Below its button, beside a rail. A name that is whole on screen gets none. |
| Run window | One row: again, debug, stop, `…`, then how it stands in words (time it runs, exit code), its address as a button with a menu (open, send a request, copy, copy for the network or the VPN) with *Open in the browser* beside it, memory. What others cannot reach is dim and says why. The list at the left only with two or more, running ones first. Errors and warnings are counted and are switches: only those lines, with their stack traces. |
| Output | The same in Run and Tests (`kit/Output.tsx`). Logs in JSON are said in words, their own frames below. *Find in output* narrows to the lines, or marks them and goes from one to the next (Enter, ⇧Enter). Dragging over lines or a click with Shift chooses whole lines, also beyond what is on screen; inside one line, words. One button copies or saves everything, what the filter shows, the chosen lines, the errors with their stack traces, or the last five minutes. Typing on the output opens the field for the program's input. |
| To do | One bar: how far it looks (All, Changed files, This file), the words with their number, a filter. Files as in Find, each mark under its file: the word, what is said, who is named, the line. `FIXME` alone has a colour. |
| Run, Spring application | A second bar under the first: Log, Endpoints, Beans, Settings, Health, then a filter. One's own come first and open, what is Spring's and the libraries' waits closed below. Names in one column, what is said of them in the next. A click goes to the code or the line of the setting; a setting that is not used is struck through and names what overrides it; a value that is not told says *hidden*. The log stays where one left it. |
| Debugger | Steps, why and where it stands (a link back there), then Values, Log, SQL, Console, Breakpoints. In a Spring program it says in quiet text whether a transaction is open there, and whose. The log of the program stands beside the values, with its own width and a switch, and is read again at every stop, so that a step shows what it wrote; where the window is narrow only its tab is left. A step changes nothing on screen until it stops again or 250 ms passed, and what was opened stays open. What differs from the stop before is in the accent. The expression box says what can follow; Enter evaluates, Shift Enter keeps watching. |
| Value over the code | A click on a value in the code, `⌥`-click on a name or `⌥F8` opens a small panel under it: the expression on top, what it came to below as a tree. Every row copies on hover and is set with F2 or a double click; right-click has the rest. What is wrong stands where the value would, in the error colour. The panel stays from step to step for a name, closes when the program goes on, on Escape or a click outside. |
| Values in the code | Quiet, after the line: where a name comes first, where it is given a value and where the program stands, never at each use, never for an object that says nothing of itself. Usages and the problem note step aside. |
| Gutter | Number, one 18 px column for every icon (`editor/iconGutter.ts`; two on a line share it), fold, changes on a thin line where the code starts. A breakpoint takes the place of its number. Nothing gets a column of its own. |
| Bookmarks | A small accent outline in the icon column, or its digit or letter in its place. The list has files as in To do; a row says the words given to it, else the line as code. |
| Names and types in the line | Smaller, `fg-3`, no box and no colour. They are no text: the cursor passes them and they are not copied. A switch in Settings and in the editor's menu. |
| Quick definition | A small window under the word with the code of the preview; ← and → step through implementations, Enter opens, Esc closes. |
| Local history | As the history of a file: versions left, the difference right. A row says in words what happened; saves in a row and files of one action are one row that opens. A label has the bookmark's sign. |
| Templates in the list | Below what the language server says, never in front of it: the word, what it does, *template* at the right, its text beside. A place to fill in is tinted with `accent-soft` until it is typed over. |
| Several cursors | All blink; those that are not the main one at 60%. The bracket at the cursor and the one it belongs to have an `accent-soft` ground, no frame. |
| Indent lines | 1 px, faint, from under a block's first line to its last; the one around the cursor is stronger. Not at the left edge, and not under a statement that only goes on. In the file tree one down each open folder, fainter. Each has a switch in Settings and as a command. |
| HTTP requests | Three parts in a row, each with its own scroll and a border to drag: the list (not saved, saved in groups, sent before), the request (Parameters, Headers, Authorization, Body), the answer. Under each other when it is narrow. One line above: method, application or *Any address*, address, environment, Save, Send. Rows of names and values end in an empty one to go on in; a tick leaves one out. *Send* is the only primary button; while it waits it is *Stop*. The answer is laid out and coloured, with find, copy and `…` for the rest. A secret that is kept is shown as `(kept)`. While it waits it says so, that there is no limit while debugging, and where the program stands. |
| `.http` files and OpenAPI | A triangle in the icon column at each request sends it, at each operation it opens the request in the HTTP window; at `paths` a menu. How it went stands after the line in small quiet letters (green below 400, red above or without an answer); a click opens it. The environment is chosen in the floating tools, those of the project first. The window has one line that says which file the request is from. |
| Containers window | Containers stand under the compose file they belong to, the rest under *Others*; a dot, the name, ports with the menu of an address, memory and processor, and how it stands in words. A program told to stop has not failed; only another exit code is red. A click shows the log beside the list, with the tools of the Run window; a click on the project shows the logs of all of it in one, each line with who said it. It looks again by itself while it is on screen and asks nothing when it is not. Clean up is a list with ticks, none set beforehand; volumes are not in it. |
| Kafka window | One line on top says which cluster is meant and what it allows; for production that line is tinted and says *Production*, on every part. Lists stand at the left, what is chosen beside them; in a narrow window they take turns. A question before a write stands in the window under that line, never in a dialog elsewhere: production wants the name typed. Failures come in plain words first, the client's own words small below. A topology goes from left to right, topics in the accent's soft colour, steps plain; what cannot be opened does not look as if it could. |
| Database window | Built like the Kafka window: one line on top says which database is meant, where it was found and whether it can be changed; production tints it. A tree of all that the database has stands at the left, groups with their counts, only those that have something; in a narrow window it and the rows take turns. A click shows a thing, the arrow opens it in place. Queries are books in a strip of quiet tabs; a green sign beside its line runs a statement. *Export* stands below every result, always at the same place. A connection that is only being written has a header of its own. Rows are plain lines with thin edges, numbers to the right, `null` in quiet italics so that it is not mistaken for a text. A changed cell is tinted and nothing is sent: the foot says how many rows differ, shows the statements, then runs them. A failure takes the place of the rows it did not bring: a small red sign, what happened as a plain title, what to do about it, the buttons; the driver's own words are folded under *Details*. Never a line of red text. The form of a connection asks for the type first; host, port and database write the address, and stay in place while the address itself is typed. *Test connection* stands at the right of the foot with its answer beside it; the answer goes with the next change. |
| Kubernetes window | Built like the Kafka window: cluster and namespace stand first on the one line on top and are switched there; production tints it. A workload is a row, its pods open below it; a dot and a short sentence say how it stands, in plain words and not in the terms of Kubernetes. Columns stand under each other. What is chosen opens beside the list. Values of secrets are dots until *Show*. Ports that are on this computer stand in a strip below the top line while there are any. |
| Database from the code | An entity opens in the same window as a table does, with one line of fields, conditions, order and limit in the code's own names and the SQL that comes of them below. Where it differs from its table stands in one line that folds; only what breaks the service has the warning colour. Marks in SQL strings are the editor's own; while nothing is connected there are none. |
| SQL a service sends | By request, newest on top: its method and path in bold, then time, status and count. One line for each statement with its values, equal ones together with how often; the count has the warning colour only when rows are read one by one. A line opens to the whole statement, why it is marked, and *Open as a query*. Before it is switched on, one sentence says what is set and that values are then in the log. |
| Performance window | One line for the application, the four parts and the recording; one below it for what is seen of that part. In the flame graph one's own code is tinted with the accent, libraries are grey; no other colour means anything. What the mouse is on is said in one line at the bottom, not in a bubble. Times and waits in words (*answer from db:5432, 12×, longest 900 ms*). The two small curves have one colour and no axes; the number beside them is what counts. |
| Numbers of a recording in the code | Quiet text behind the line, *38% · waited 1.2 s*; in the warning colour only from a tenth of the time on. A click opens the window; a switch there hides them all. |
| Compose files and Dockerfiles | A triangle in the icon column at `services:`, at each service and at the first `FROM`; its menu starts, builds, stops and follows the log in a terminal. |
| Breakpoint form | A click on a line's number, or beside it where there is no icon, puts a breakpoint or takes it away; the pointer shows a pale dot where it would go. One form (`views/breakpoints.tsx`) over the code by right-click and beside the list: on, only when, from hit, only after another, say and do not stop, remove once it stopped. Each change holds at once; no Save. |
| IntelliJ colours | A theme of fixed colours, light and dark, beside those built from one seed (`FAMILIAR` in `kit/theme.ts`). It has every name the others have and no other; components never ask which theme is on. |
| Dragging | Pointer events only (`core/drag.ts`): the desktop shell keeps the system's drag and drop, so `draggable` never works. A tab or a rail icon goes between tabs, onto a pane, onto its right or lower edge (split), or onto a rail; the landing place is tinted. |
| Picker | A command's one question (theme, branch, a new name): a short list with a field, near the top, centred (`shell/Palette.tsx`), with live preview where there is something to preview. |
| Comment box | Under the lines it is about, `raised` with one line around it, at most 720 px and never wider than what is seen. The + shows only on the line under the pointer. What is not sent yet carries the chip *Not sent*. No avatars, no bubbles. |
| Agent changes | A review list above the agent's reply box: files to review with +/− counts, per-file Accept and Reject, and Accept all / Reject all for long sessions. |
| kbd | Mono 10 px, 1 px `line`, 2 px radius. |
| Status line (the bottom bar) | 24 px on `panel`, 11 px text, clickable parts get hover fill. **Left: where one is** — repository, folders, file with its icon, then class and method of the cursor; a long way scrolls under a 3 px bar with its end in sight, and fades at the side where there is more. a click shows it in the files, a right-click opens something in it or copies its path. **Right: four places and the corner**, a thin line between those that show something: what goes on (only while it does), the file, the project, the app. Signs with tooltips; words only when they say something new (`Java`, but `Java: starting`; the address one's commits get only when it is not the one the settings want, or when switched on; an encoding only when it is not UTF-8; the connection only when it is lost). The corner under *Settings*, always at the same place, is the app's own: about, reload, restart, and behind it everything else; a right-click on the bar or *Settings, Appearance* chooses what shows, and what is switched off comes back while it needs the person. A new entry goes into one of the four places or behind the corner, never simply at the end. No product names. |
| Update | One word with an arrow in the status line, in accent: *Update*, *Downloading*, *Restart to update*. No notice, no dot, no window by itself. A click opens a small panel at the corner: version, what is new, one primary button with the size. What a restart would stop or lose is named, and then asked. |
| Toast | Bottom right above the status line, at most three, `raised` with a 1 px line (`danger` line for errors), text and at most one or two actions, a close button. Info and success hide after 5 s; errors stay. History in the palette. |
| Hover card | One box (`raised`, 1 px `line-strong`, overlay shadow, no radius). Sections divided by a 1 px line: problems at the pointer first (severity word in its colour, message, source such as "Java"), then the signature in mono, then docs in `fg-2`. Never the browser's native tooltip. |
| Waiting message | In the talk where it will stand, at reduced strength, with what happens to it and *Send now* and *Cancel*. It never replaces the work under way. |
| Compaction | A hairline across the talk with a few words: from how much to how much. The summary opens on a click. |
| Scrollbar | 10 px (`--scrollbar`), no border, track or arrows; thumb `control-hover`, `line-strong` on hover, `fg-3` while dragged; follows the theme. |
| Key caps | Always from the active keymap: one `kbd` per key, a small gap between chord strokes. Never hard-coded. |
| Section label | 11 px, weight 550, `fg-3`, sentence case. |
| Empty state | One sentence of what is missing and one action. No illustration. The centre with no file open lists the next steps with their keys; with no folder open the window shows a welcome list. |
| Padding | Text never touches a border: rows, headers and cells keep at least `--sp-5` (12 px) from a vertical line. |

### Choosing, running and output (product owner, 2026-12-24)

- **No `<select>` of the browser or the system.** `kit/Select.tsx`: `Select` for one of a
  list, `Combo` for a box one types in that also knows good answers. Both open the app's own
  menu, as wide as the box, with a tick at what is chosen now.
- **Coverage is a tint behind the line's number**, green, amber or red, from the theme. No
  extra column. The words are on hover, what one can do on a click. Percentages never flatter:
  not quite all is not 100 %.
- **Run buttons in the code** are one joined control on the theme's soft accent, no
  border: run, debug, more. While it runs the same place says Stop with a red square; the
  control keeps its colour. Run and debug icons have the accent everywhere. Green and red
  only say how something ended or that it lives. Behind it, in this order: how it ended (opens the result), then the author and the
  usages, all in one row. Never two rows above one method.
- **Projects in Changes** are a plain list with room between them: no bands, cards or borders. The one
  at hand has a soft accent fill behind its head; ticked boxes are tinted, not filled.
  Pull (down), push (up), sync (both ways) and the dots stand together in every project's second line,
  flat: in the accent with a number where there is something to do, quiet otherwise, with their words
  from 400 px. The round arrow only ever means fetch. In the top bar the same sign and number stand
  beside the branch without a fill; its menu begins with *Open Git panel*. Say *Fetched 2 min ago*,
  *Up to date*; never that a server is asked.
- **The session panel** has the surface of the talk: no fill, title or boxes of its own. The line of the
  session's head goes on over it, a hairline parts it from the talk below that, and one stands between its
  parts. A quiet word stands over rows of 30 px; the
  arrow to fold one shows on hover. A part with nothing in it is not there, and what the list at the left
  leads to is not repeated. Its button is the list with dots (`overview`), at the same place when open and
  shut; the signs of a pane are only for panes of the window. As tabs it is a row of signs with their number;
  only the open one has its name when there is little room. It pushes the talk down, never over it, and closes
  by its tab, the cross or Esc. What it shows is not said again above the message box.
- **The model** in the message box: its name is whole; effort and size beside it give way first.
- **Ask Git** is no panel: it makes the open session ready for Git and says so above the message box, once.
- **The Git panel** has parts, chosen by a row of words with a soft fill: Commit, Shelf, Stash, Local
  history. What was put aside is a name with a quiet line under it (files, branch, when); *Bring back*
  is on the row, the rare things behind its dots, and each file opens to its difference. The sign at the
  end of the words shows files as a list or in their folders, for all four parts at once; the tree has
  only the files concerned, a lone folder joins the one above it, and what a file's row can do its folder can.
- **Pages of Settings** are cards (`Group`): a title with its one *Add* at the right, then rows with
  what it is, a quiet line below, and the choice or the dots at the right edge. A form opens inside
  its card. Long lists are folded, found by name, and read only as far as they are seen.
- **Ways to go on** (`Way`): where nothing is open or an organisation is empty, each choice is a
  flush row with an icon, what it does as its label, and one sentence on what happens. No cards.
  Say "organisation" and "project"; "workspace" is only for the ones the daemon keeps.
- **The top bar is flat and short**: where one is at the left (workspace, repository and
  branch), the search in the middle, running at the right. After a line, at the very
  end, the app's own buttons: settings now, one or two more later. No boxes around groups. What has
  its own place elsewhere is not repeated here: panels open from the rails and by key, the
  lens by key and from a tab's menu.
- **It runs one thing**: a dot, its name, its port or how it ended, then run, debug, stop, and
  more (coverage, attach, change code, output, stop all, settings). A small number on stop says how many others run; stop then asks
  which. The list under the name (`shell/RunPanel.tsx`): running anywhere, this repository, the
  open file, tests run last, what has no setting yet, other repositories. A click chooses; the
  buttons of a row act at once. Tests started in the code are chosen by that.
- **Beside the line number** the triangle carries a tick or a cross in its corner; while it
  runs it is a square that stops it.
- **A failed test** washes the line that failed and says why at its end; the row above says
  only "Failed". Both go when it runs again.
- **Output** (`kit/Output.tsx`, the same for runs and tests) follows its end until one
  scrolls up. A program's own colours win; else time and thread are quiet, the level and
  what warnings and errors say are coloured, the logger has the accent, frames of libraries
  are folded and one's own frames are links.
- **A program that stopped by itself** says why in one line above its output (the last
  cause, or Spring's own words); a click goes there.
- **Many values at once:** wherever a table of names and values is filled in, pasting a list
  fills it, and the same list can be edited as text.

## 11. Responsive

- First-class from day one (D-101). Under 760 px: one stack at a time, and a slim dock pinned
  to the bottom with one icon per stack (the icon of the view it shows), same arrangement data.
- Coarse pointers: controls and rows grow to 36–40 px; close buttons always visible.
- Every component is built to work at 360 px wide and with touch; this is checked in
  batches at milestones, not on every change.

## 11a. Native feel (a desktop app, not a web page)

The product owner's rule (2026-12-19): nothing may feel like a website. The base styles
(`kit/base.css`) and the app shell (`App.tsx`) enforce the defaults; new code must not undo them.

- **Scrolling.** Nothing bounces (`overscroll-behavior: none` on the page, `contain` on every
  scroll area, so a scroll never spills into the panel behind). A strip scrolls one way
  only: tab bars and other horizontal strips set `overflow-y: hidden`, lists set
  `overflow-x: hidden` (rows truncate with an ellipsis). Anything that overlaps a border
  (`margin: -1px`) sits in a container that clips the other axis. Horizontal strips take the
  mouse wheel sideways, and keep the active item in view. No smooth-scroll animations.
- **Selection.** Chrome text (tabs, menus, trees, buttons, labels, headers, status line) is not
  selectable. Text people work with is: the editor, the terminal, inputs, and anything marked
  `.selectable` (error messages, log output, paths shown for copying).
- **Pointer.** The text cursor over text one can put a cursor in or select (code, terminal, inputs,
  `.selectable`); the arrow everywhere else, buttons, gutters and notes in the code included, as in native apps. The hand only
  on real links: ⌘/Ctrl+click navigation in code and links to the web.
- **Context menu.** Never the browser's (Back, Reload, Inspect). Our own menu where there is
  something to do (section 10 "Context menu"); text fields keep the system's Cut/Copy/Paste.
- **Dragging.** What is dragged says beside the pointer what letting go would do; the place that takes it
  has a 1 px `accent` edge, Esc gives up. Icons and images cannot be dragged out; a file dropped on the window never
  navigates away from the app.
- **Stillness.** No layout shift on hover or focus (no borders that appear and push content,
  no bold on hover); hover shows a background, nothing moves.

## 12. Review checklist (every UI change)

1. Any item from section 2 present? Remove it.
2. Every colour, size, radius and duration comes from a token (`tokens.css`, `--c-*`).
3. At most one primary button per region; at most one chip per row.
4. Mono only on code, paths, ids, keys, numbers.
5. Labels sentence case, plain verbs, no marketing words.
6. Works at 360 px and with keyboard only; focus visible.
7. Light and dark both checked.
8. Native feel (section 11a): scroll each new scroll area to both ends with wheel and trackpad
   (nothing drifts on the other axis, nothing bounces, nothing scrolls the panel behind); try
   to select chrome text (it must not select); right-click it (our menu or nothing); check the
   cursor is the arrow.

## 13. Sources

- Hallmark anti-patterns (Nutlope/hallmark), as summarised at instagit.com.
- Pixelslop AI slop pattern catalog (npm `pixelslop`, `ai-slop-patterns.md`).
- Impeccable by pbakaus: `reference/craft-floor.md`, `reference/colorize.md`, and the
  catalogue at impeccable.style/slop.
- The product owner's "Delivery Desk" UI skeleton (tokens, layout and component kit).
