# Reactive wallpapers: Design and Patch Bay

> Historical design. Desktop playback is now outside the editor. **Save project** writes the project file for an external player; see the [README](../../../README.md).

A wallpaper can keep its drawn appearance or respond to the machine. For
example, the rider's board can spin faster as CPU utilization rises, while the
spot ink shifts from coral to teal as the battery fills. Neither binding should
require exporting a file or keeping an editor window open.

## One scene, two views

- **Design** in `wallpaper.studio.ui` edits the ordinary `wallpaper.studio.svg`
  scene. The fixed values remain intact while bindings are active.
- **Patch Bay** in the same editor connects a system source, through a mapping,
  to a visual parameter of the scene. The preview shows the resolved result.
  Show the source reading, unit and mapped value; let the user simulate a
  reading or battery state in the preview without affecting the desktop.
- **Export SVG** keeps the existing standalone export of the Design scene; it
  needs no sensors or plugin. **Apply to desktop** saves the Design scene and
  its bindings together for `wallpaper.studio.bind`, the Noctalia plugin.
  The plugin drives `wallpaper.studio.svg` and owns playback independently of
  the editor. Editing a draft does not change the desktop until Apply.

## What a cable means

Each target accepts zero or one source. A source may drive several targets;
its mappings are independent. Identify targets by the generator's scene field
paths, not display labels. For example, CPU utilization can map linearly from
0–100% to 2–24 RPM at `icon.punk.rider.spin_rpm`. Battery charge can drive
`zine.spot` through a user-selected color ramp. Boolean or enum targets take
thresholds or state choices rather than interpolated numbers. Only offer valid
values for the target type. Output paths and export controls are not visual
targets. No multi-source expressions or custom signal providers in v1.

Unplugging a cable restores the target's Design value, including its generator
default if unset. An unavailable sensor uses the same fallback and is labeled
unavailable, not reported as zero. A binding to an inactive scene branch does
not change the branch selected in Design.

## Sources and input bounds

| Source | Reading | Input bounds |
| --- | --- | --- |
| Battery | Optional double charge percentage plus power state | 0.0–100.0% for charge |
| CPU utilization | Percent busy | 0–100% |
| RAM usage | Percent used | 0–100% |
| GPU utilization | Percent busy | 0–100% |
| Upload | Outgoing transfer rate, Mbit/s | Editable min/max per cable |
| Download | Incoming transfer rate, Mbit/s | Editable min/max per cable |
| Temperature | Sensor temperature, °C | Editable min/max per cable |

Battery is one source, not a combination of two signals. `ON_BATTERY` and
`PLUGGED` can both carry a fractional charge; `PLUGGED` includes full or
not charging while on external power. `NO_BATTERY` has no charge. A cable
can map charge normally and override the result by state (for example, blue
when plugged in). Without an override or charge, use the Design value.

Offer editable presets for absolute readings, such as 0–100 Mbit/s or
40–85 °C. Selecting a preset fills the two fields; the user can change either.
Require finite bounds with min < max. Clamp the reading before mapping it;
a spike must not change the saved scale or another cable's bounds.

## Desktop lifecycle and failure behavior

Reuse the output takeover and persistent wallpaper surface pattern from
`M4jor-Tom/wl-svg-bg.py`; do not use its SVG file picker as the binding
interface. Sample the live sources in the runtime and apply mappings to the
base scene, not yesterday's mapped values. Avoid restarting the renderer or
restarting an animation on every sample. Rebuild the scene for structural
changes; leave playback alone when the resolved scene has not changed.
Validate the resolved scene with the generator. A rejected scene leaves the
last good wallpaper visible and reports why. Stopping playback returns the
outputs to Noctalia.

## Acceptance checks

1. In the browser, connect one source to two targets with different mappings.
   Change one mapping; the other is unchanged. The editor cannot leave two
   sources connected to one target. Unplugging restores its Design value.
2. Simulate 62.5% on battery, 62.5% plugged, and no battery. Verify the
   gradient, configured state override and Design fallback respectively.
3. Set a temperature preset to 40–85 °C, edit it to 50–80, then feed 40, 65
   and 95 °C. They map to the start, midpoint and end. Reject equal or reversed
   bounds. Exercise upload and download separately and verify a missing GPU
   reading is not shown as 0% utilization.
4. Apply a CPU-to-spin binding and close the editor. Changing CPU readings
   still changes the desktop speed without resetting the spin on every tick.
   Stopping the plugin restores the Noctalia wallpaper.
5. Export the same Design scene without the plugin running. Its SVG is still
   self-contained and does not depend on host readings.
