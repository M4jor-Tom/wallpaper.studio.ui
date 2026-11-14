//! What the form offers. This is the one place this repository restates
//! something `parameters.proto` already says, which is why the drift test at
//! the bottom fails when the two disagree.
//!
//! `path` is a dotted path into the config JSON, and it is also each control's
//! `name` attribute -- form encoding keys on `name`, so the two are one thing.
//! A `oneof` is a `Choice`: its value names which branch is present.
//!
//! A field is shown, and sent, only when every `Gate` from `gates()` holds:
//! the branch it sits under is the selected one, the toggle it sits under is
//! checked, some selected item carries one of its mood block's moods, and a
//! colour that can follow is not following. `cfg::holds` decides each gate for
//! a posted form; the generated stylesheet states the same gates in CSS.

use bgsvg::mood::{MOODS, Mood};

pub enum Field {
    Number {
        path: &'static str,
        label: &'static str,
        min: i64,
        max: i64,
        step: i64,
        def: i64,
    },
    Enum {
        path: &'static str,
        label: &'static str,
        values: &'static [&'static str],
        def: &'static str,
    },
    Choice {
        path: &'static str,
        label: &'static str,
        branches: &'static [&'static str],
        def: &'static str,
    },
    /// A message that is merely present: checked sends `{}`.
    Toggle {
        path: &'static str,
        label: &'static str,
        def: bool,
    },
    /// A proto `bool`: checked sends `true`, unchecked sends nothing (the
    /// proto3 zero). Separate from `Toggle` because that one sends `{}`.
    Flag {
        path: &'static str,
        label: &'static str,
    },
    /// `follow` is the label of a checkbox that, while checked, omits the
    /// colour from the config so the renderer derives it.
    Color {
        path: &'static str,
        label: &'static str,
        def: &'static str,
        follow: Option<&'static str>,
    },
}

impl Field {
    pub fn path(&self) -> &'static str {
        match self {
            Field::Number { path, .. }
            | Field::Enum { path, .. }
            | Field::Choice { path, .. }
            | Field::Toggle { path, .. }
            | Field::Flag { path, .. }
            | Field::Color { path, .. } => path,
        }
    }
}

/// One condition on a field being shown and sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    /// `choice` selects `branch`; an unposted choice means `def`.
    Branch {
        choice: &'static str,
        branch: &'static str,
        def: &'static str,
    },
    /// The toggle at this path is checked.
    Toggle(&'static str),
    /// Some selected item carries one of the moods of the `MOODS` block.
    Mood {
        block: &'static str,
        moods: &'static [Mood],
    },
    /// The colour at this path is not following something else.
    Unfollowed(&'static str),
}

/// The gates a field answers to, in the order branch, toggle, mood, follow.
pub fn gates(field: &Field) -> Vec<Gate> {
    let path = field.path();
    // the segment after `parent.`, when `path` sits under `parent`
    let under = |parent: &'static str| path.strip_prefix(parent)?.strip_prefix('.');
    let mut out = Vec::new();
    for f in FIELDS {
        if let Field::Choice { path: c, def, .. } = f
            && let Some(rest) = under(c)
        {
            let branch = rest.split('.').next().unwrap_or(rest);
            out.push(Gate::Branch {
                choice: c,
                branch,
                def,
            });
        }
    }
    for f in FIELDS {
        if let Field::Toggle { path: t, .. } = f
            && under(t).is_some()
        {
            out.push(Gate::Toggle(t));
        }
    }
    for (block, moods) in MOODS {
        if is_mood_block(block) && under(block).is_some() {
            out.push(Gate::Mood { block, moods });
        }
    }
    if let Field::Color {
        path,
        follow: Some(_),
        ..
    } = field
    {
        out.push(Gate::Unfollowed(path));
    }
    out
}

/// A `MOODS` key that is neither a `Choice` branch nor a `Toggle`: a block of
/// settings that belongs to a mood as a whole.
fn is_mood_block(key: &str) -> bool {
    !FIELDS.iter().any(|f| match f {
        Field::Choice { path, branches, .. } => branches.iter().any(|b| {
            key.strip_prefix(path)
                .and_then(|r| r.strip_prefix('.'))
                .is_some_and(|r| r == *b)
        }),
        Field::Toggle { path, .. } => *path == key,
        _ => false,
    })
}

pub static FIELDS: &[Field] = &[
    Field::Number {
        path: "seed",
        label: "Seed",
        min: 0,
        max: 4294967295,
        step: 1,
        def: 0,
    },
    Field::Choice {
        path: "background",
        label: "Background",
        branches: &["trihex", "summit", "treeline", "halfpipe"],
        def: "trihex",
    },
    Field::Enum {
        path: "background.trihex.motion",
        label: "Background motion",
        values: &["STATIC", "SCAN", "LIGHTS", "CLOSEOPEN"],
        def: "STATIC",
    },
    Field::Enum {
        path: "background.trihex.image",
        label: "Background image",
        values: &["NONE", "STARFIELD"],
        def: "NONE",
    },
    Field::Enum {
        path: "background.summit.snow",
        label: "Snow",
        values: &["FLURRY", "NO_SNOW", "BLIZZARD"],
        def: "FLURRY",
    },
    Field::Enum {
        path: "background.treeline.snow",
        label: "Snow",
        values: &["FLURRY", "NO_SNOW", "BLIZZARD"],
        def: "FLURRY",
    },
    Field::Enum {
        path: "background.halfpipe.snow",
        label: "Snow",
        values: &["FLURRY", "NO_SNOW", "BLIZZARD"],
        def: "FLURRY",
    },
    Field::Choice {
        path: "icon",
        label: "Icon",
        branches: &["hexatri", "ship", "punk", "park", "local"],
        def: "hexatri",
    },
    Field::Enum {
        path: "icon.hexatri.motion",
        label: "Icon motion",
        values: &["ROTATE", "STATIC"],
        def: "ROTATE",
    },
    Field::Enum {
        path: "icon.punk.rider.gear",
        label: "Gear",
        values: &["BOARD", "CROSSED_SKIS"],
        def: "BOARD",
    },
    Field::Number {
        path: "icon.punk.rider.spin_rpm",
        label: "Spin (turns a minute)",
        min: 0,
        max: 30,
        step: 1,
        def: 8,
    },
    Field::Flag {
        path: "icon.punk.rider.counter_clockwise",
        label: "Spin counter-clockwise",
    },
    Field::Enum {
        path: "icon.punk.rider.motion",
        label: "Head motion",
        values: &["STILL", "BOB", "SWAY"],
        def: "STILL",
    },
    Field::Number {
        path: "icon.punk.rider.bpm",
        label: "Beat (bpm)",
        min: 40,
        max: 200,
        step: 1,
        def: 96,
    },
    Field::Flag {
        path: "icon.punk.crest_wave",
        label: "Crest wave",
    },
    Field::Flag {
        path: "icon.punk.rainbow_flow",
        label: "Rainbow flow",
    },
    Field::Flag {
        path: "icon.punk.chatter",
        label: "Chatter",
    },
    Field::Enum {
        path: "icon.punk.eyes",
        label: "Eyes",
        values: &["STILL", "POP"],
        def: "STILL",
    },
    Field::Enum {
        path: "icon.park.rider.gear",
        label: "Gear",
        values: &["BOARD", "CROSSED_SKIS"],
        def: "BOARD",
    },
    Field::Number {
        path: "icon.park.rider.spin_rpm",
        label: "Spin (turns a minute)",
        min: 0,
        max: 30,
        step: 1,
        def: 8,
    },
    Field::Flag {
        path: "icon.park.rider.counter_clockwise",
        label: "Spin counter-clockwise",
    },
    Field::Enum {
        path: "icon.park.rider.motion",
        label: "Head motion",
        values: &["STILL", "BOB", "SWAY"],
        def: "STILL",
    },
    Field::Number {
        path: "icon.park.rider.bpm",
        label: "Beat (bpm)",
        min: 40,
        max: 200,
        step: 1,
        def: 96,
    },
    Field::Flag {
        path: "icon.park.pompom",
        label: "Pompom",
    },
    Field::Flag {
        path: "icon.park.lens_flow",
        label: "Lens flow",
    },
    Field::Flag {
        path: "icon.park.glint",
        label: "Glint",
    },
    Field::Flag {
        path: "icon.park.breath",
        label: "Breath",
    },
    Field::Color {
        path: "icon.park.beanie",
        label: "Beanie",
        def: "#e63946",
        follow: Some("Beanie follows spot ink"),
    },
    Field::Enum {
        path: "icon.local.rider.gear",
        label: "Gear",
        values: &["BOARD", "CROSSED_SKIS"],
        def: "BOARD",
    },
    Field::Number {
        path: "icon.local.rider.spin_rpm",
        label: "Spin (turns a minute)",
        min: 0,
        max: 30,
        step: 1,
        def: 8,
    },
    Field::Flag {
        path: "icon.local.rider.counter_clockwise",
        label: "Spin counter-clockwise",
    },
    Field::Enum {
        path: "icon.local.rider.motion",
        label: "Head motion",
        values: &["STILL", "BOB", "SWAY"],
        def: "STILL",
    },
    Field::Number {
        path: "icon.local.rider.bpm",
        label: "Beat (bpm)",
        min: 40,
        max: 200,
        step: 1,
        def: 96,
    },
    Field::Flag {
        path: "icon.local.beard_wind",
        label: "Beard wind",
    },
    Field::Flag {
        path: "icon.local.frost",
        label: "Frost",
    },
    Field::Flag {
        path: "icon.local.glint",
        label: "Glint",
    },
    Field::Flag {
        path: "icon.local.breath",
        label: "Breath",
    },
    Field::Color {
        path: "zine.spot",
        label: "Spot ink",
        def: "#e63946",
        follow: None,
    },
    Field::Toggle {
        path: "overlay.matrix",
        label: "Matrix rain",
        def: false,
    },
    Field::Number {
        path: "overlay.matrix.angle",
        label: "Rain angle",
        min: 0,
        max: 360,
        step: 1,
        def: 0,
    },
    Field::Color {
        path: "overlay.matrix.color",
        label: "Rain colour",
        def: "#395e53b3",
        follow: None,
    },
];

/// The proto enum each control corresponds to. Only the *names* live here --
/// the values come from FIELDS, so the list the form offers and the list the
/// drift test verifies cannot disagree.
#[cfg(test)]
const ENUM_PROTO_NAMES: &[(&str, &str)] = &[
    ("background.trihex.motion", ".svg_builder.Trihex.Motion"),
    ("background.trihex.image", ".svg_builder.Trihex.Image"),
    ("background.summit.snow", ".svg_builder.Snow"),
    ("background.treeline.snow", ".svg_builder.Snow"),
    ("background.halfpipe.snow", ".svg_builder.Snow"),
    ("icon.hexatri.motion", ".svg_builder.Hexatri.Motion"),
    ("icon.punk.rider.gear", ".svg_builder.Rider.Gear"),
    ("icon.punk.rider.motion", ".svg_builder.Rider.Motion"),
    ("icon.park.rider.gear", ".svg_builder.Rider.Gear"),
    ("icon.park.rider.motion", ".svg_builder.Rider.Motion"),
    ("icon.local.rider.gear", ".svg_builder.Rider.Gear"),
    ("icon.local.rider.motion", ".svg_builder.Rider.Motion"),
    ("icon.punk.eyes", ".svg_builder.Punk.Eyes"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use prost::Message;
    use prost_types::{DescriptorProto, FileDescriptorSet};
    use std::collections::BTreeMap;

    type Enums = BTreeMap<String, Vec<String>>;

    /// What the form declares, keyed by proto name.
    fn declared() -> Enums {
        let mut out = Enums::new();
        for f in FIELDS {
            if let Field::Enum { path, values, .. } = f {
                let name = ENUM_PROTO_NAMES
                    .iter()
                    .find(|(p, _)| p == path)
                    .map(|(_, n)| (*n).to_string())
                    .unwrap_or_else(|| format!("UNMAPPED:{path}"));
                out.insert(name, values.iter().map(|v| (*v).to_string()).collect());
            }
        }
        out
    }

    fn walk(prefix: &str, m: &DescriptorProto, out: &mut Enums) {
        for e in &m.enum_type {
            out.insert(
                format!("{prefix}.{}", e.name()),
                e.value.iter().map(|v| v.name().to_string()).collect(),
            );
        }
        for n in &m.nested_type {
            walk(&format!("{prefix}.{}", n.name()), n, out);
        }
    }

    /// Every enum in the locked renderer's own descriptor, fully qualified.
    fn found() -> Enums {
        let set = FileDescriptorSet::decode(bgsvg::params::DESCRIPTOR)
            .expect("bgsvg::params::DESCRIPTOR is a FileDescriptorSet");
        let mut out = Enums::new();
        for file in &set.file {
            let pkg = file.package();
            for e in &file.enum_type {
                out.insert(
                    format!(".{pkg}.{}", e.name()),
                    e.value.iter().map(|v| v.name().to_string()).collect(),
                );
            }
            for m in &file.message_type {
                walk(&format!(".{pkg}.{}", m.name()), m, &mut out);
            }
        }
        out
    }

    /// The whole comparison in one place, so the test asserts on exactly what a
    /// developer would be told.
    fn compare(declared: &Enums, found: &Enums) -> Vec<String> {
        // Zero enums parsed is indistinguishable from zero drift, so refuse to
        // report success on a descriptor we plainly failed to read.
        if found.len() < declared.len() {
            return vec![format!(
                "parsed {} enums but the form declares {} -- the descriptor was unreadable, not clean",
                found.len(),
                declared.len()
            )];
        }
        let mut problems = Vec::new();
        for (name, values) in found {
            let Some(want) = declared.get(name) else {
                problems.push(format!(
                    "{name}: the schema has this enum; src/schema.rs does not declare it"
                ));
                continue;
            };
            for v in values {
                if !want.contains(v) {
                    problems.push(format!(
                        "{name}.{v}: in parameters.proto, not offered by the form"
                    ));
                }
            }
            // the reverse direction: a value the form offers that upstream
            // removed would render a control the renderer rejects
            for d in want {
                if !values.contains(d) {
                    problems.push(format!(
                        "{name}.{d}: offered by the form, not in parameters.proto"
                    ));
                }
            }
        }
        problems
    }

    #[test]
    fn gates_follow_the_path() {
        let g = |p: &str| gates(FIELDS.iter().find(|f| f.path() == p).unwrap());
        assert_eq!(g("seed"), vec![]);
        assert_eq!(
            g("icon.punk.rider.gear"),
            vec![Gate::Branch {
                choice: "icon",
                branch: "punk",
                def: "hexatri"
            }]
        );
        assert_eq!(
            g("overlay.matrix.angle"),
            vec![Gate::Toggle("overlay.matrix")]
        );
        assert_eq!(
            g("zine.spot"),
            vec![Gate::Mood {
                block: "zine",
                moods: &[Mood::Zine]
            }]
        );
        assert_eq!(
            g("icon.park.beanie"),
            vec![
                Gate::Branch {
                    choice: "icon",
                    branch: "park",
                    def: "hexatri"
                },
                Gate::Unfollowed("icon.park.beanie"),
            ]
        );
    }

    #[test]
    fn the_form_offers_every_enum_value_the_schema_has() {
        let problems = compare(&declared(), &found());
        assert!(
            problems.is_empty(),
            "drift: {} problem(s)\n  {}\n\nadd the value to FIELDS (and ENUM_PROTO_NAMES if this is a new enum)",
            problems.len(),
            problems.join("\n  ")
        );
    }

    /// compare() is only trustworthy if it can fail. An enum the form does not
    /// declare at all must be reported, not skipped.
    #[test]
    fn compare_reports_an_undeclared_enum() {
        let mut found = Enums::new();
        found.insert(".a.B".into(), vec!["X".into()]);
        found.insert(".a.C".into(), vec!["Y".into()]);
        let mut declared = Enums::new();
        declared.insert(".a.B".into(), vec!["X".into()]);
        let problems = compare(&declared, &found);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains(".a.C"), "{}", problems[0]);
    }
}
