# Reactive Patch Bay Implementation Plan

> Historical plan. The desktop playback tasks are superseded: this repo ships the editor and saves `active.json`, not a desktop plugin or service. See the [README](../../../README.md).

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Author a signal-driven scene in `wallpaper.studio.ui` and keep it playing on a Noctalia desktop after closing the editor.

**Architecture:** Keep both deliverables in this repository. Share one Rust resolver and the existing pinned `bgsvg` library between editor preview and desktop playback. Ship `wallpaper.studio.bind` as an optional Linux plugin, not as a second editor. A persistent WebKitGTK surface displays generated SVG; the Noctalia service coordinates who owns the outputs.

**Tech stack:** Rust 2024, `bgsvg`, Askama, tiny_http, htmx, browser SVG, Linux procfs/sysfs, WebKitGTK/layer-shell, Noctalia Luau, Nix. No graph editor framework or bundler.

**Spec:** [Approved reactive patch bay design](../specs/2026-12-06-reactive-patch-bay-design.md).

## Global constraints

- Zero or one source per target; one source may feed multiple independently configured cables. Simulations never reach the applied scene.
- Seven sources: battery, CPU, RAM, GPU, upload, download, temperature. Percentages use 0–100; battery charge is optional `f64` with `ON_BATTERY`, `PLUGGED`, `NO_BATTERY`. Unknown is not zero.
- Rates use Mbit/s, temperature °C. Both have editable per-cable bounds and presets; require finite min < max; clamp, don't autoscale.
- Preserve Design values, inactive branches, standalone SVG export, generator validation and reduced motion. No shell expressions, multi-source formulas, or writes to Interlock to run tests.

---

## Starting points and delivery gates

Paths below are relative to `wallpaper.studio.ui`. `src/schema.rs::FIELDS` describes controls and their gates; `src/cfg.rs::build` makes the base config. `src/main.rs::preview` already keeps the last good render on error, and `download` exports the base SVG. Do not fork the renderer or expose two copies of its parameters. The reference plugin is `M4jor-Tom/wl-svg-bg.py` at `04a6ddf`, not a Noctalia QML plugin. Its `<img src="file://…">` shell cannot update the inner SVG; its `onExit` cannot reliably give outputs back.

Work in two testable milestones: **resolver + desktop-independent editor** (1–3), then **desktop playback and deployment** (4–6). Do the WebKit check in task 4 before completing plugin packaging; a picture of the wallpaper is not evidence that animation phase survives an update. Run Rust commands inside `nix develop`; start with `cargo test` and record the clean baseline. Use temporary XDG directories and a nested/test Wayland session for desktop checks.

### 1. Define the scene document and resolve a cable without hardware

**Files:** create `src/bindings.rs`; modify `src/main.rs`, `src/cfg.rs`, `src/schema.rs`, `Cargo.toml`, `Cargo.lock`. Put unit tests next to the resolver. Add `serde` with derive for the document types, not another config framework.

**Contract:** `Project { version, design, size, cables }`, where `design` is generator JSON, `size` is `[width,height]`, and `cables` is keyed by a schema path. Define `Samples` with optional numeric readings and battery state/charge. `resolve(&Project, &Samples) -> Result<Resolved, String>` returns a cloned, validated scene and per-cable readings/results/reasons for the UI. No IO in this function. Example wire format:

```json
{"version":1,"design":{"icon":{"punk":{}}},"size":[1920,1080],"cables":{"icon.punk.rider.spin_rpm":{"source":"cpu","map":{"kind":"range","out":[2,24]}}}}
```

- [ ] Start with the example as a Rust test. Feed 50% CPU and assert `resolved.scene["icon"]["punk"]["rider"]["spin_rpm"] == 13`; resolve the **same project** with no sample and assert the key is absent. `cargo test bindings` must go red first.
- [ ] Implement typed range, color-ramp, and threshold mappings. Use `t = ((x-min)/(max-min)).clamp(0.0,1.0)` after validating the bounds. Round integral target values once, interpolate color channels between ordered stops (respect the target's alpha constraint), and choose named bool/enum values at sorted thresholds. A battery state override takes precedence over charge, including an explicit override for `NO_BATTERY`.
- [ ] Reuse `Field`, `gates` and the dotted setter; select only known visual targets. Evaluate branch gates from the Design scene including implicit defaults; do not infer an active branch from a missing leaf. Choice/toggle controls that select scene structure remain in Design; enum leaves such as snowfall are bindable. A missing fixed color that follows another color is not a nonexistent branch: a cable may temporarily supply it; unplugging restores the follow behavior. Preserve whole-scene `bgsvg::load` validation, e.g. `CLOSEOPEN` without an image.
- [ ] Test fan-out, independent ranges, wrong target kinds/paths, non-finite/equal/reversed bounds, fractional charge, each override and inactive `icon.punk` when `ship` is selected. Reject an unknown document version; never interpret an output path as a target. Run `cargo test`; commit `feat(bindings): resolve typed cables against a fixed scene`.

### 2. Acquire real samples and prove unavailable differs from idle

**Files:** create `src/signals.rs`; register in `src/main.rs`. **Interface:** `Sampler::sample(&mut self) -> Samples` for both consumers. Inject a proc/sys root and elapsed time into the collection logic so tests do not depend on the machine.

- [ ] Start with fixture assertions: `1_000_000` received bytes and `250_000` transmitted bytes in one second give **8 download, 2 upload** Mbit/s. A missing or reset counter yields unavailable for that interval. Run `cargo test signals` and observe failure.
- [ ] CPU: delta busy/total ticks from `/proc/stat` (idle includes iowait; do not double count guest ticks). RAM: `100 * (1 - MemAvailable/MemTotal)`. Network: read rx/tx for the default-route interface, use monotonic elapsed time, reset history on interface change. First observation is unavailable, not zero. Document the interface rule.
- [ ] Battery: discover present batteries and online external supplies in `/sys/class/power_supply`. Prefer `energy_now/energy_full` or same-unit charge pairs for fractional percent; fall back to `capacity`. Select a deterministic primary battery and name it in the source description. An unreadable directory is *unknown*, successful enumeration with no present battery is `NO_BATTERY`, and full on AC is `PLUGGED`. Don't guess AC state from charge percent.
- [ ] GPU: use a readable DRM `device/gpu_busy_percent`; temperature: prefer a CPU package sensor via hwmon or thermal zones, convert millidegrees to °C. If no supported sensor exists, display unavailable; name the device/sensor used rather than silently equating GPU memory with utilization. Keep non-Linux editor builds functional with unavailable live sources and working simulation.
- [ ] Exercise first/second reads, disconnects, a known zero, full on AC, `625/1000` energy on AC, a sensor permission failure, and absent GPU. Run `cargo test signals` then `cargo test`; commit `feat(signals): sample system readings with explicit availability`.

### 3. Deliver the patch bay, simulation and unchanged export

**Files:** modify `src/page.rs`, `src/main.rs`, `templates/page.html`, `templates/preview.html`, `assets/styles.css`; create `templates/patch.html`, `assets/patch.js`. **Consumes:** `Project`, `Sampler`, `resolve`. Keep one Design form; a serialized `cables` field carries the patch through form posts including theme changes. Simulation values are separate preview fields. Use `include_str!` for new assets.

- [ ] Write route/template tests for a CPU → RPM cable: simulated 50% shows `50%` and `13 RPM`; unplug shows the Design speed. Assert `/download.svg` yields the Design render with or without the preview fields. Run `cargo test patch` to see these fail.
- [ ] Render three columns: sources, mapping controls, and target sockets from the field catalogue. Use native buttons/selects plus connecting SVG lines; choosing a source then a target must also work by keyboard. A target already connected offers Replace or Disconnect, never a second incoming edge. Summarize the connection in text; do not convey connectivity by color alone.
- [ ] Add numeric endpoints, editable color stops, bool/enum thresholds, and battery state choices. Give each absolute cable its own editable bounds (rate presets e.g. 10/100/1000 Mbit/s starting at 0; temperature e.g. 40–85 or 30–100 °C). All presets fill inputs rather than locking them. Show units, live/mocked reading, resolved value, unavailable or inactive reason. Post through the Rust resolver; do not duplicate mapping math in JS.
- [ ] Poll preview only in the open Patch Bay, at most once per second with one in-flight request. Maintain sampling history across polls. Reuse last-good error handling. Changing simulation, view, theme or Design fields must not write a desktop project. Switching back to live clears simulation; `/download.svg` ignores bindings and samples.
- [ ] Run `cargo test`, then use Playwright CLI against `cargo run -- --port 5183`: drive one source to two targets; change one cable, simulate all battery states, change temperature bounds to 50–80 and feed 40/65/95, reject 80–80, disconnect, change view/theme, export. Inspect the downloaded/saved SVG, not just the banner. Commit `feat(editor): author and simulate connections in the patch bay`.

### 4. Prove playback updates without resetting movement

**Files:** create `assets/playback.js`, `tests/playback.html`; modify `flake.nix` if a new test directory is needed in its source fileset. **Interface:** `updateWallpaper(svgText)` updates an inline SVG in an already loaded local document. Feed it **only** output of the validated generator, never user-provided SVG, URLs or JavaScript. Share it with the editor's live Patch Bay so polling doesn't reset the preview either.

- [ ] Use actual generated punk SVGs for 6 and 12 RPM. In a WebKit browser fixture keep references to a `.zspin` node and its CSS animation, wait until it has visibly advanced, change speed, and check `newNode === oldNode`, duration halves and normalized phase does not jump back to zero. Repeat several times. The control implementation `stage.innerHTML = svgText` must fail the identity check.
- [ ] Parse the new SVG off-screen. If structure matches, update changed text/attributes on existing nodes only; equal input is a no-op. On duration changes capture current animation phase before mutation and restore the equivalent time against the new duration, accounting for delay/direction. Do not globally disable animations around the edit. For a structural change replace the SVG subtree once, not the WebView; retain the old scene if parsing fails. Respect `prefers-reduced-motion` and zero RPM.
- [ ] Check spot-color-only updates preserve the spin, structural changes update the scene, malformed input preserves the last good frame, and repeated identical input causes no DOM mutations. Run the fixture with Playwright for DOM assertions **and in WebKitGTK** for phase continuity. If WebKit cannot pass this gate, stop and revise the playback strategy before building the service. Commit `feat(playback): preserve running SVG animation on live updates`.

### 5. Persist Apply and run the generator without the editor

**Files:** create `src/desktop.rs`, `src/frames.rs`; modify `src/main.rs`, `templates/page.html`. **Interfaces:** `POST /apply` persists `Project` at `$XDG_CONFIG_HOME/wallpaper.studio.ui/active.json` (`~/.config` fallback). `wallpaper-studio-ui --frames` is a headless mode of the same installed binary: no window or HTTP listener. It reads the applied project and emits newline-delimited JSON such as `{"svg":"<svg …>…</svg>"}` to stdout. Log diagnostics on stderr only.

- [ ] Write a filesystem test with an injected config dir. Apply a valid project, capture its bytes, attempt a bad apply, assert bytes unchanged. Ensure simulation values are never serialized. A non-Apply route must leave the directory untouched. Run `cargo test desktop` red.
- [ ] Validate size, document version, Design and cables; write via private temporary file and atomic rename in the same directory. Guard mutating HTTP requests with a per-session token and loopback host/origin checks; a foreign POST must produce no write or IPC. Keep the existing server loopback-only. Report storage failure separately from “saved, plugin not running”. Reopen the applied scene and cables for editing: reconstruct Design controls from known paths/defaults and test round-trip for omitted fields and oneof branches.
- [ ] Add a testable frame step taking `(&Project, &Samples)`. Keep the previous **successful** resolved scene/size. If unchanged, emit nothing; otherwise render using `bgsvg::render_to_string`, emit one escaped JSON record and flush. On error keep last good output and log a changed diagnostic once. Headless mode checks for a newly applied document while running; reload on atomic replacement without respawning. Wait between samples and stop cleanly on closed pipe.
- [ ] Test sequence 6 RPM → same → 12 RPM → invalid → valid: exactly three frame records when the final valid value differs from 12, no blank record. Launch under a temporary `XDG_CONFIG_HOME`, close editor, verify frame output continues independently. Run `cargo test`, browser-check Apply/status/reopen with isolated config; commit `feat(runtime): save applied scenes and stream changed renders`.

### 6. Package the Noctalia runtime and verify output ownership

**Files:** create `desktop/surface.py`, `desktop/plugin/plugin.toml`, `desktop/plugin/service.luau`, `desktop/home-module.nix`; modify `flake.nix`, `README.md`. **Consumes:** `--frames` stdout, `assets/playback.js`, fixed active project path. Publish Linux-only `packages.bind` and `homeModules.bind`; leave existing editor packages and the generator pin unchanged. Use upstream code only under its license/attribution terms.

- [ ] Write a monitor-set self-check for `surface.py`: `{DP-1} → {DP-1,HDMI-A-1} → {} → {DP-1}` creates/destroys just those surfaces, then replays the last successful frame to the new monitor. Run `python desktop/surface.py --self-check` before implementing. Explicit Stop must work even when no monitors are awake.
- [ ] Reuse the reference GTK4/layer-shell setup, including library load order, background anchors, noninteractive surfaces and monitor hotplug. Launch **one** `--frames` child; read asynchronously, update each ready WebView with `updateWallpaper` using a safely serialized argument, and cancel/reap the child on exit. Keep one current frame for a new view. No polling an SVG file, page reload per sample, or editor server requirement.
- [ ] Package `theta/wallpaper.studio.bind` with a `takeover` service and a user unit distinct from `wl-svg-bg.service`. Add plugin commands for Apply/start and Stop; match the installed plugin API's command hook. The editor invokes a fixed argv (`noctalia msg plugin theta/wallpaper.studio.bind:takeover all apply`), never scene text. Re-Apply reloads the document without restarting a healthy unit. With no applied project, claim no outputs. On startup failure restore Noctalia and report the error. Implement Stop as an explicit live command that releases outputs **before** teardown: `onExit` alone cannot release them in the reference host. Document and test disable/uninstall behavior separately; if the host drops teardown effects, don't claim disable is equivalent to Stop. Refuse concurrent ownership with the old wallpaper plugin; don't stop someone else's unit silently.
- [ ] Add package checks for the surface self-check, plugin manifest/entries, packaged JS and executable paths. Run `cargo fmt --check`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `nix build .#server .#bind`, `nix flake check`. Verify no Linux-only imports/dependencies entered the ordinary editor package on Darwin.
- [ ] In a test Noctalia session: Apply, close editor, provoke a CPU change, observe speed with no phase reset; re-Apply a new Design without a service restart. Plug/unplug an output, test absent battery/GPU, force a bad scene, Stop and verify native wallpaper **visually returns**. Check `journalctl --user -u wallpaper-studio-bind.service` for errors. Record any hardware-dependent test not run instead of marking it passed. Document setup, supported sensors/fallbacks, coexistence, and Stop. Run `/simplify` then `ponytail-review` and recheck changed code. Commit `feat(noctalia): run and release reactive desktop wallpapers`.

## Acceptance coverage

Spec checks 1–3 (fan-out, battery, bounds) → tasks 1–3. Check 4 (live CPU spin after editor exit and output release) → tasks 4–6. Check 5 (export without plugin) → task 3 and the unchanged editor package in task 6. No host configuration switch, release, or GitHub push is required by this plan.
