# wallpaper.studio

A browser editor for `wallpaper-studio-svg` configs. Inputs edit a JSON config and the
rendered SVG updates live -- no more reading `parameters.proto` by hand and
running a binary to see what a change did.

## Running it

```bash
nix run
```

That is the whole thing, and it needs no checkout to be in. What runs is one
binary: the stylesheet and a vendored copy of htmx are compiled into it, the
renderer is linked in as a library, and the SVG is drawn in the same process
that serves the page. No bun, no `node_modules`, no bundler, nothing read from
your working tree. Install it with `nix profile install`, or depend on
`packages.default` from another flake, and it behaves the same way.

On Linux the window is [surf](https://surf.suckless.org/): a bare WebKitGTK
view, no tabs and no toolbar, around 280 MiB resident. That is roughly the
floor -- an SVG this size has to be drawn by a real engine, so the choice is
which WebKit or Blink, not whether to have one. Closing the window stops the
server, and `^C` in the terminal closes the window; there is no way to leave
half of it running.

Because surf has to be told a URL before the server could print one, the port
is pinned: `127.0.0.1:5174` here, `127.0.0.1:5173` for the dev server below, so
the two can run side by side. If something already holds the port -- a second
editor, usually -- the app says so and stops rather than opening a window onto
it. For your own browser, another port, or a server with no window at all,
`nix build .#server` gives you the binary; it takes `--port N`, and 5173 is
what it picks without one. Use `--port 0` to let the OS choose a free port.
The server binds only to `127.0.0.1`. Open `http://127.0.0.1:PORT/` or
`http://localhost:PORT/`; POSTs must come from the same host and port.

To work on the editor rather than just run it:

```bash
nix run .#dev
```

Same window, same shared lifetime, but cargo over your working tree. Nothing
reloads by itself any more -- the page is built by the binary, so there is no
HMR left to speak of -- and a rebuild is a `^C` and a rerun. That one does need
a checkout to run from, and it is the one window that can lie to you: `nix run`
opens a URL keyed to the build's store path, so WebKit cannot answer it from an
older build's cache, and a dev server has no such key. If the window looks
older than your checkout, `rm -rf ~/.surf/cache`. Or take the pieces apart:

```bash
nix develop
cargo run
```

`nix develop` provides the toolchain: **cargo** and **rustc**, **clippy** and
**rustfmt**, and the **protoc** that `wallpaper-studio-svg`'s build script shells out to.
Everything else -- `cargo run`, `cargo test`, `cargo clippy` -- runs inside
that shell. Every path links the same `wallpaper-studio-svg` revision, the one `Cargo.lock`
names, so none of them can render through a different module.

**Save draft in this browser** replaces one local draft for this browser profile,
host and port. It holds the design, size and mappings, not readings or a session token.
Clearing site data removes it. To recover an old version 1 `active.json`, use
**Import legacy project** (up to 1 MiB), then save the draft if you want to keep it.
Studio never looks for or writes that file. Import replaces the form, not the saved draft.
Custom sizes allow 1–32768 pixels per side and aspect ratios up to 64:1.

## The two layers

| layer | holds |
|---|---|
| **stage** | the rendered SVG, fixed to the window and cropped to it, at the selected output's aspect ratio |
| **dock** | one hand-written widget per config field -- a stepper for the seed, a segmented control per enum, a picker for colour, a tab per mood -- plus the export controls, floating on the render |

A wallpaper is judged full-bleed, so the render is the page rather than a
picture on it: giving it a column could only letterbox it, since the window's
aspect ratio is not the output's. The dock is one translucent card over the
top-left of it -- `--glass` is `--panel` at 86%, which is as transparent as it
can be and still hold its labels at 4.5:1 over a render of any colour. It is
`min(320px, 100%)` wide and scrolls inside itself, so the render stays whole at
every window size.

The config never appears as text: it goes in through the controls, and the
only thing that comes back out is a render.

## How it works

One page and one form. Every control's `name` is its dotted path into the
config -- `seed`, `background.trihex.motion`, `overlay.matrix.color` -- so the form is
the config, spelled the only way a browser can spell one. Editing a config or
export field posts the whole form to `/preview`; the server rebuilds the JSON
from those paths and renders it. `patch.js` passes the SVG to `playback.js`,
which updates matching nodes in place to preserve animation progress and
replaces the drawing only if its structure changes. htmx swaps the banner and
Patch Bay cells out of band. A rejected preview leaves the last good drawing
in place and the routes available for editing.

The dock opens on Blueprint. Switching mood tabs shows that mood's controls
without posting a preview or changing the scene. You can keep a Blueprint
ground while choosing a Zine icon, for example. Seed and export are shared.

In Patch Bay, use the bottom-left **+** to add an output such as CPU. Use that
row’s right-hand **+** to connect an input with its default mapping. Hover or
focus the row to add another branch (the **+** stays visible on touchscreens).
Select a connected input to edit or disconnect it. Moving an input to another
output requires **Replace**. **Readings** simulates inputs; blank means unavailable.
Only the player reads live signals. Studio does not inspect sensors or location.

Patch Bay offers targets on active Design elements only when changing the target
can affect the scene. For example, rider BPM needs a moving head or a beat-driven
effect such as Chatter. A saved route that can turn either on also counts, even
if the current reading is low or unavailable. A route that loses its last use
stays connected but inactive until the effect becomes possible again.

The form is the current draft. Previewing or exporting does not save it.
Opening the editor with a fresh GET restores the last saved Design and cables,
not unsaved edits or simulated readings. If nothing has been saved, the
editor starts with defaults. The theme is stored separately in a cookie.

## Publishing a wallpaper

- **Export Design SVG** writes the ordinary, possibly animated `.svg` without mappings.
- **Export Reactive SVG** writes a pair: `name.reactive.svg` and `name.reactive.json`.
  The SVG alone shows the Design in a modern browser. Keep the two files together
  and run `wallpaper-play --reactive /path/to/name.reactive.svg` for live inputs.
  Select the SVG, not the JSON. Neither export includes preview readings or drafts,
  and you can close Studio after exporting.

Both actions write to `$XDG_DOWNLOAD_DIR` or `$HOME/Downloads` and respect your
umask. If either name is taken, Studio chooses a new stem for both files, such as
`name-2.reactive.svg` and `name-2.reactive.json`. The editor reports both paths
on success or explains why the export failed.

The SVG declares the values it accepts in an inline JSON Schema under
`<signals xmlns="urn:wallpaper-play:signals:3">` in its metadata. Each signal
sets a CSS property (`rpm` sets `--rpm`), with the Design as fallback. The
version 1 JSON file holds `mappings` keyed by those same names. Change a source
there without editing the drawing, or remove the file to use external publishers
only. Restart the player to pick up changes. Each new reactive export gets its
own `$id` and publication directory; editing the JSON keeps the same identity.
For example, to drive `rpm` from CPU:

```json
{"version":1,"mappings":{"rpm":{"source":"cpu","map":{"kind":"range","out":[2,24]}}}}
```

`color_ramp` and `threshold` stops use fractions from 0 to 1. Network and
temperature inputs need `bounds`; battery `overrides` are keyed by power state.
Switches use drawing indices (Design is 0), while seed values keep their units.

Rider speed, beat, ink and Matrix use CSS. For a live Matrix angle, a larger
rain field rotates while its characters stay upright; at rest the original field
is used. The live field's diagonal may be at most eight times the short side.
Switches and seeds select pre-rendered drawings. The export supports up to 16
combinations including Design and seeds below 16777216. Limits are 16 MiB for
the SVG, 250,000 XML nodes, 256 levels of nesting and 1 MiB each for the schema
and mappings. Studio rejects inactive routes and invalid combinations. Narrow
the seed range or disconnect a switch if there are too many drawings. Use a current
browser with CSS `round()`, `abs()` and `@scope` support.

## The renderer and bindings

`wallpaper-studio-svg` draws the scene. Studio and `wallpaper-play` use the
same revision of `wallpaper-bind` to evaluate mappings, with simulated readings
in Studio and live readings in the player. Keep their Bind pins in sync.
To upgrade either library, change its `rev` in `Cargo.toml`, run `cargo check`
to refresh `Cargo.lock`, then update `cargoLock.outputHashes` in `flake.nix`.

## Checks

```bash
cargo test         # schema drift, mappings, drafts, routes and exports
cargo clippy --all-targets -- -D warnings
nix build .#server # the same tests, sandboxed, from Cargo.lock alone
```

`nix flake check` builds the server and runs its tests, including the field,
enum and mood checks against the generator's protobuf descriptor.
On Linux, `nix develop --command make verify` also runs the Playwright checks
in headless Chromium. Use `nix develop --command make browser` to build and
run just those checks: editor interactions, imports, exports and animation
continuity, including reduced motion.
