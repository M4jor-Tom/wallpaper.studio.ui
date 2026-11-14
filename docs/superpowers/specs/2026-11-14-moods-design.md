# Moods — the editor on the zine-era renderer

**Status:** designed · **Date:** 2026-11-14

## Why

`bgsvg` `46922b0` added a second mood: **zine**, a black print with three
snowy grounds (summit, treeline, halfpipe), three rider heads (punk, park,
local) and a spot ink. In the same revision the trihex settings moved under
`background.trihex` (upstream ADR 0017). The editor pins `f9ea3ed`. Adopting
`46922b0` (already done on `feature/bump-bgsvg` with `cargo update -p bgsvg`)
fails 9 tests and leaves every zine item unreachable from the dock.

The user wants a new editor version where everything the renderer accepts can
be set from the form, and where moods **mix freely** in one scene: a zine head
on the blueprint lattice, the matrix rain over a mountain. Upstream's roadmap
pairs adopting the schema with a mood filter built on `bgsvg::mood::MOODS`, a
public table keyed by the same dotted paths `FIELDS` already uses.

## Goals

- Every config choice the renderer accepts has a control. The exception is
  `output.*`: the export section already owns resolution.
- One on/off toggle per mood in `bgsvg::mood::Mood::ALL`. Each category lists
  the options of every mood that is on (behaviour below).
- The download is named the way the CLI names its files,
  `{prefix}-{slug}-{w}x{h}.svg`. `prefix` comes from upstream's
  `Scene::prefix()`, which is `trihex` or `zine`.
- What the dock shows and what reaches the renderer come from one Rust rule,
  so they cannot disagree.
- A future upstream addition (a new enum value, field, branch or mood row)
  fails a test here instead of quietly going missing from the dock.

## Non-goals

- **No client JavaScript of our own.** htmx stays the only script, and showing
  and hiding stays in CSS.
- **Mood toggles do not persist.** A reload resets them to all on, the same way
  it resets the config. Only the theme cookie outlives a request.
- **No friendlier enum labels.** `NO_SNOW` and `CROSSED_SKIS` show raw, as
  every enum does today.
- **No config migration.** The editor never saves or loads a config, so the
  breaking schema change has nothing to rewrite here.
- **No changes upstream.** Its API is taken as given.
- **No change to the export section, the themes' behaviour or the window's
  cache key.** The one theme change is the rename below.

## Anti-goals

The work fails, even if every test passes, if:

- **toggling a mood changes the scene.** Turning a mood on or off must never
  change the config, the render or the download.
- **a selected item is hidden.** The reader would no longer see what is in
  their own scene.
- **the dock and the config disagree.** That means a hidden field reaching the
  renderer, or a shown field not reaching it.

## Behaviour (approved by the user)

```
│ MOODS                                      │
│ [■ BLUEPRINT ■][■ ZINE ■]                  │  both on at first load
│ BACKGROUND                                 │
│ [■TRIHEX■][SUMMIT][TREELINE][HALFPIPE]     │
│ ICON                                       │
│ [■HEXATRI■][SHIP][PUNK]                    │  a row that is too wide
│ [PARK][LOCAL]                              │  for the dock wraps
```

1. **The toggles.** There is one toggle per mood, and there is no "All". Every
   category (background, icon, the rain toggle) lists the options of every
   mood that is on.
2. **A selected item always shows.** Its mood can be off: a hexatri icon on a
   summit ground with Blueprint off keeps hexatri visible and checked. Once
   another icon is picked, hexatri disappears until Blueprint is on again.
3. **Every mood off** needs no special case. Rule 2 leaves the current picks,
   one per category.
4. **Mood-wide settings follow the scene, not the toggles.** Spot ink shows
   when a zine background or head is selected, whatever the toggles say. A
   zine head on the trihex lattice gets its spot ink.
5. **Reload resets the toggles to all on.**
6. **New moods.** The toggle row comes from `Mood::ALL`, so a third upstream
   mood gets a toggle with no change here.
7. **The park beanie.** A checkbox labelled "Beanie follows spot ink" is on by
   default, and while it is on the beanie is omitted from the config (empty
   means follow `zine.spot`). Unchecking it shows a colour picker, and the
   beanie is then sent.

## The fields

`FIELDS` in dock order. `{g}` stands for each of `punk`, `park` and `local`,
in that order: one block of five rows per head.

| path | kind | label | values / range | default |
|---|---|---|---|---|
| `seed` | Number | Seed | 0–4294967295 | 0 |
| `background` | Choice | Background | trihex summit treeline halfpipe | trihex |
| `background.trihex.motion` | Enum | Background motion | STATIC SCAN LIGHTS CLOSEOPEN | STATIC |
| `background.trihex.image` | Enum | Background image | NONE STARFIELD | NONE |
| `background.summit.snow` | Enum | Snow | FLURRY NO_SNOW BLIZZARD | FLURRY |
| `background.treeline.snow` | Enum | Snow | same | FLURRY |
| `background.halfpipe.snow` | Enum | Snow | same | FLURRY |
| `icon` | Choice | Icon | hexatri ship punk park local | hexatri |
| `icon.hexatri.motion` | Enum | Icon motion | ROTATE STATIC | ROTATE |
| `icon.{g}.rider.gear` | Enum | Gear | BOARD CROSSED_SKIS | BOARD |
| `icon.{g}.rider.spin_rpm` | Number | Spin (turns a minute) | 0–30 | 8 |
| `icon.{g}.rider.counter_clockwise` | Flag | Spin counter-clockwise | | off |
| `icon.{g}.rider.motion` | Enum | Head motion | STILL BOB SWAY | STILL |
| `icon.{g}.rider.bpm` | Number | Beat (bpm) | 40–200 | 96 |
| `icon.punk.crest_wave` | Flag | Crest wave | | off |
| `icon.punk.rainbow_flow` | Flag | Rainbow flow | | off |
| `icon.punk.chatter` | Flag | Chatter | | off |
| `icon.punk.eyes` | Enum | Eyes | STILL POP | STILL |
| `icon.park.pompom` | Flag | Pompom | | off |
| `icon.park.lens_flow` | Flag | Lens flow | | off |
| `icon.park.glint` | Flag | Glint | | off |
| `icon.park.breath` | Flag | Breath | | off |
| `icon.park.beanie` | Color + follow | Beanie / "Beanie follows spot ink" | #rrggbb | follow on; the picker starts at #e63946 |
| `icon.local.beard_wind` | Flag | Beard wind | | off |
| `icon.local.frost` | Flag | Frost | | off |
| `icon.local.glint` | Flag | Glint | | off |
| `icon.local.breath` | Flag | Breath | | off |
| `zine.spot` | Color | Spot ink | #rrggbb | #e63946 |
| `overlay.matrix` | Toggle | Matrix rain | | off |
| `overlay.matrix.angle` | Number | Rain angle | 0–360 | 0 |
| `overlay.matrix.color` | Color | Rain colour | #rrggbb, plus the schema alpha | #395e53b3 |

The numeric defaults are the renderer's own defaults, so posting them renders
the same as omitting them. A spin of 8 is the same as an unset `spin_rpm`, and
a beat of 96 is the same as a `bpm` of 0. An emptied number is omitted, as
today. An out-of-range number reaches the renderer, and its error message goes
in the banner, as today.

My calls in this table:
- **The rider row order** is spin before direction, rather than the proto's
  order.
- **Spot ink sits after the icon blocks, before the rain.** It colours both the
  grounds and the heads.
- **The labels.**

## Design (approach 1: the CSS is generated from `FIELDS`)

### Field kinds

`Number`, `Enum`, `Choice` and `Color` are unchanged. `Toggle` keeps its
meaning: *a message is present*, so checked posts `{}`. Two additions:

- **`Flag`** is a proto `bool`. Checked sends `true`, and unchecked is omitted
  (the proto3 zero). It renders as a checkbox row, like `Toggle`. It is a
  separate kind because `Toggle`'s checked value is `{}`, not `true`.
- **A colour that can follow.** A `Color` gains an optional *follow* label.
  When it has one, the page renders a checkbox row for it, checked by default,
  followed by the picker row. While the checkbox is checked the colour is
  omitted from the config, and the picker row is hidden. The picker still
  posts its value while hidden (hidden inputs are submitted), and `build`
  ignores it. The checkbox's form key and id must not be any `FIELDS` path or
  id. Its row's `data-field` has to start with `icon.park.`, so that rule 1
  hides it when park isn't selected. It must not equal `icon.park.beanie`, or
  rule 3 would hide the checkbox together with the picker.

### Visibility: one rule, two outputs

A field with path `p` is shown, and sent, when all of the following hold:

1. **Branches.** For every `Choice` `c` where `p` starts with `c.path + "."`,
   the segment after it must be the selected branch: the posted value, else
   `c.def`. For every `Toggle` `t` where `p` starts with `t.path + "."`, `t`
   must be posted.
2. **Mood blocks.** Let `k` be a `MOODS` key that is neither a `Choice` branch
   nor a `Toggle`; today that is only `zine`. If `p` starts with `k + "."`,
   some *selected item* must carry one of `k`'s moods. The selected items are
   each `Choice`'s selected branch (`background.summit`, `icon.punk`) and each
   posted `Toggle`.
3. **Follow.** A following `Color` is shown only while its follow checkbox is
   unposted.

`cfg::visible(field, form)` implements this. It replaces today's two
hard-coded prefixes, and `build` uses it as now.

The same rule is emitted as CSS: a generated `<style>` in `page.html`'s
`<head>` replaces the two hand-written `:has()` rules in `assets/styles.css`.
Rows are flat siblings in `#controls`, so each rule only has to test its own
ancestors:

```css
/* rule 1, once per Choice branch and per Toggle */
#controls:not(:has(#f-icon-punk:checked)) [data-field^="icon.punk."] { display: none }
#controls:not(:has(#f-overlay-matrix:checked)) [data-field^="overlay.matrix."] { display: none }
/* rule 2: the list is every MOODS item carrying the block's mood */
#controls:not(:has(:is(#f-background-summit, …, #f-icon-local):checked)) [data-field^="zine."] { display: none }
/* rule 3 */
#controls:has(#<follow-id>:checked) [data-field="icon.park.beanie"] { display: none }
```

**The mood filter** is generated alongside, once for each item in `MOODS`
that is a `Choice` branch or a `Toggle`. An item is hidden when it is not
checked and none of its moods' toggles are checked. For a `Choice` branch that
means the radio and its label. For a `Toggle` it means the whole row, so the
rain checkbox disappears only while unchecked. These rules are scoped to
`#cfg`, because the toggles sit outside `#controls`:

```css
#cfg:not(:has(#mood-blueprint:checked)) :is(#f-icon-ship:not(:checked), #f-icon-ship:not(:checked) + label) { display: none }
```

(An item carrying several moods lists them all in the `:is()`. No such item
exists today, and the generator handles it for free.)

`display: none` also takes a hidden radio out of arrow-key navigation, so a
keyboard can't land on an option it cannot see.

The template outputs it with `|safe`. Inside `<style>` the browser does not
decode entities, so an escaped `"` would break every attribute selector.
Everything in the generated CSS comes from static tables (`FIELDS`, `MOODS`,
`Mood::ALL`), never from the request. A test asserts that every path, branch
and mood name is made only of `[A-Za-z0-9_.-]`, so a future name can't break a
selector.

The rows above are the only bodies that rule 1 has to cover. The selectors are
illustrative, and the exact shape is the builder's.

### The mood toggles

- A `<fieldset class="seg">` with the legend "Moods", inside `<form id="cfg">`,
  after `#error` and before `#controls`. It reuses the segmented look: a
  checked toggle is filled with `--accent`, and the focus ring rules already
  cover a checkbox in `.seg`.
- One checkbox per `Mood::ALL`: `name="mood"`, `value` and label from
  `as_str()`, and `id="mood-{as_str}"`.
- **Checked state.** On a GET (no form yet) every toggle is checked. On a
  posted form a toggle is checked if it was posted, so absent means off. A
  theme press or Enter keeps the toggles as they were.
- `cfg::build` never reads `mood`. A test asserts that the same config with the
  toggles on, off or mixed builds identical JSON.
- **No preview on a toggle** (my call). Today `#stage` triggers on `input` from
  `#cfg`, and the toggles live inside `#cfg`. A toggle would therefore post a
  preview, and the swapped-in SVG, byte-identical as it is, would restart
  every animation. The trigger narrows to `input` from `#controls` and from
  `#export`.
- **Reading the toggles.** `cfg::get` returns the first value only, so the
  toggles are read by matching any posted `mood` pair.

### The default of a following colour

The follow checkbox is the only *config* checkbox that is checked by default.
The mood toggles are too, but `build` never reads them. A posted
form reads it the way it reads every checkbox: absent means unchecked. The
only request with no form is the first GET, and its icon is hexatri, so the
beanie is not visible then and the gap cannot be reached. A test pins that
reasoning.

### Choices with more options

The icon row has five options, and a `.seg-track` that is too wide wraps
instead of overflowing the 320px dock. How it wraps is the builder's call. It
is verified in the browser at 320px.

### The download name

`download()` builds `{scene.prefix()}-{scene.slug()}-{w}x{h}.svg`, replacing
the literal `trihex`. The existing name tests change only where the schema
paths did. A new test covers a summit ground, which gives `zine-summit-…`.

### Drift tests (`src/schema.rs`)

1. **Enum values.** This is the existing test, with `ENUM_PROTO_NAMES` grown.
   Several paths now share one proto enum: `Snow` three times, and
   `Rider.Gear` and `Rider.Motion` once per head. `declared()` must check every
   path's values. Today a later path overwrites an earlier one, which would let
   a typo in punk's copy hide behind park's.
2. **Field coverage** (new; my call). Walk the descriptor from
   `.svg_builder.Parameters` and skip `output`.
   - **Leaves:** every scalar, enum or string field must be the path of a leaf
     kind in `FIELDS` (Number, Enum, Flag or Color), and the reverse must also
     hold.
   - **Branches:** every oneof branch must be a `Choice` branch or a `Toggle`.
   - **Caught:** a new punk flag, which the enum test alone would miss.
   - **Watch out:** `rider.spin_rpm` is `optional`, and proto3 gives it a
     *synthetic* oneof (`_spin_rpm`, with `proto3_optional` set on the field).
     That oneof is not a `Choice`.
3. **Catalogue coverage** (new). Every `MOODS` key must be a `Choice` branch, a
   `Toggle`, or a prefix of some `FIELDS` path. Every `Choice` branch and every
   `Toggle` must have a `MOODS` row, or the filter has an item it cannot
   place.

### The light theme's name (decided by the user)

The theme button shown under the light palette reads "Blueprint", which is now
also a mood. It is renamed **Light**: the visible text becomes `Light`, and the
`aria-label` becomes `Theme: Light. Switch.`, so that the visible word stays
inside the accessible name (WCAG 2.5.3). "Void" is unchanged. The page test
that pins the label and the comment in `main.rs` that names the button follow
suit. Capitalising it as `Light` to match `Void` is my call.

### Nix and version

- `flake.nix`: refresh `cargoLock.outputHashes."bgsvg-0.1.0"`. `nix build`
  prints the value it wanted.
- The version goes from 0.1.0 to 0.2.0 in `Cargo.toml` and in `flake.nix`'s
  `version` (my call). The editor now speaks a schema the old one rejects.

### Docs and comments

- **`README.md`:**
  - the example paths in "How it works" (`background.motion` becomes
    `background.trihex.motion`)
  - the dock row in "The two layers", which gains the mood toggles
  - the drift-check paragraph, which gains the two new coverage tests
- **The comments in `cfg.rs` and `styles.css`** that say the CSS mirrors
  `visible()` with two `:has()` rules: they now say it is generated.

## Approaches

1. **Generate the visibility CSS from `FIELDS` and `MOODS` — picked.** One
   function turns paths into selectors, so the dock and the renderer cannot
   drift apart. It costs about 30 lines of Rust that read less plainly than
   CSS. The user picked it because upstream keeps growing.
2. **Hand-write about 15 `:has()` rules in `styles.css`.** This is today's
   pattern, and the CSS reads plainly. But every new upstream item becomes a
   `FIELDS` row plus a CSS rule, and the test that keeps the two matched is
   about as much code as the generator in approach 1.
3. **Build the form from the descriptor — rejected.** The descriptor carries
   no labels, ranges or defaults. Upstream keeps those in comments, so a
   second table would be needed anyway (upstream ADR 0016 rejected proto
   options for the same reason: prost drops them).

Refreshing the form from the server on each change was ruled out early. It
would re-render the controls on every keystroke and lose focus and caret,
which `preview()` exists to avoid.

## Verification

- `nix develop -c cargo test`, then
  `cargo clippy --all-targets -- -D warnings`, `nix build .#server` and
  `nix flake check`.
- **In the browser** (playwright-cli, on `nix run .#dev`, port 5173):
  - each mood off and on
  - the selected item staying visible when its mood is off
  - every mood off
  - spot ink appearing on a zine head over trihex
  - the beanie follow checkbox
  - the icon row wrapping at 320px
  - a zine download's filename
  - the render unchanged when only the toggles move
- **The real window.** Take a screenshot of the `nix run` window (surf)
  before calling it done.

## Left to the builder

- The follow checkbox's form key and id, within the constraint above.
- Where the CSS generator lives, and whether it is computed once or per page.
- How the 15 rider rows are written. Writing them out is fine.
- How `.seg-track` wraps.
- Test layout, and how the existing tests are re-keyed onto the new paths.

## Calls made without the user

- The field labels, the rider row order and where spot ink sits.
- The field-coverage drift test (2).
- No preview request when a mood is toggled (the trigger narrows to
  `#controls` and `#export`).
- The 0.2.0 version bump.

**Status:** approved by the user on 2026-11-14, with the theme rename above
in place of my call to keep "Blueprint".
