//! Studio-bindable semantic fields, checked against the generator schema.
//!
//! `path` is a dotted path into the config JSON. A `oneof` is a `Choice`: its
//! value names which branch is present.
//!
//! A field is semantically visible only when every `Gate` from `gates()` holds:
//! its parent branch or toggle is selected, its mood block is active, and a
//! followable colour is not following. `visible` evaluates these conditions
//! against a supplied selector, independently of any editor form.

use wallpaper_studio_svg::mood::{MOODS, Mood};

pub enum Field {
    Number {
        path: &'static str,
        min: i64,
        max: i64,
        def: i64,
    },
    Enum {
        path: &'static str,
        values: &'static [&'static str],
        def: &'static str,
    },
    Choice {
        path: &'static str,
        branches: &'static [&'static str],
        def: &'static str,
    },
    /// A message that is merely present: checked sends `{}`.
    Toggle { path: &'static str, def: bool },
    /// A proto `bool`: checked sends `true`, unchecked sends nothing (the
    /// proto3 zero). Separate from `Toggle` because that one sends `{}`.
    Flag { path: &'static str },
    /// `follow` marks a colour whose value can be derived from another setting.
    Color {
        path: &'static str,
        def: &'static str,
        follow: bool,
    },
}

impl Field {
    /// Structural selectors belong to Design, not to the patch bay.
    pub fn bindable(&self) -> bool {
        !matches!(self, Field::Choice { .. } | Field::Toggle { .. })
    }

    /// The matrix angle is a double; all other numeric fields are uint32.
    pub fn integral(&self) -> bool {
        matches!(self, Field::Number { path, .. } if *path != "overlay.matrix.angle")
    }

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

/// Something the reader can switch on, and that settings can sit under: a
/// `Choice`'s branch or a `Toggle`. These are also the `MOODS` keys that name
/// a control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    /// `choice` selecting `branch` (`icon.punk`); an unposted choice means
    /// `def`.
    Branch {
        choice: &'static str,
        branch: &'static str,
        def: &'static str,
    },
    /// The toggle at this path (`overlay.matrix`).
    Toggle(&'static str),
}

impl Item {
    /// The item's own dotted path, which every setting under it extends.
    pub fn path(self) -> String {
        match self {
            Item::Branch { choice, branch, .. } => format!("{choice}.{branch}"),
            Item::Toggle(t) => t.to_string(),
        }
    }
}

/// The item a `MOODS` key names, or `None` for a mood block (`zine`): a set
/// of settings that belongs to a mood as a whole and has no control of its
/// own.
pub fn item(key: &str) -> Option<Item> {
    FIELDS.iter().find_map(|f| match f {
        Field::Choice {
            path,
            branches,
            def,
            ..
        } => {
            let b = key.strip_prefix(path)?.strip_prefix('.')?;
            let branch = branches.iter().find(|x| **x == b)?;
            Some(Item::Branch {
                choice: path,
                branch,
                def,
            })
        }
        Field::Toggle { path, .. } if *path == key => Some(Item::Toggle(path)),
        _ => None,
    })
}

/// The `MOODS` keys that carry any of `moods`.
pub fn rows_with(moods: &[Mood]) -> impl Iterator<Item = &'static str> + '_ {
    MOODS
        .iter()
        .filter(move |(_, ms)| ms.iter().any(|m| moods.contains(m)))
        .map(|(k, _)| *k)
}

/// One condition on a field being shown and sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    /// The field sits under this item, which has to be on.
    Item(Item),
    /// Some item that is on carries one of the moods of the `MOODS` block.
    Mood {
        block: &'static str,
        moods: &'static [Mood],
    },
    /// The colour at this path is not following something else.
    Unfollowed(&'static str),
}

/// The gates a field answers to, in the order items, mood, follow.
pub fn gates(field: &Field) -> Vec<Gate> {
    let path = field.path();
    // the segment after `parent.`, when `path` sits under `parent`
    let under = |parent: &'static str| path.strip_prefix(parent)?.strip_prefix('.');
    let mut out = Vec::new();
    for f in FIELDS {
        match f {
            Field::Choice { path: c, def, .. } => {
                if let Some(rest) = under(c) {
                    let branch = rest.split_once('.').map_or(rest, |(b, _)| b);
                    out.push(Gate::Item(Item::Branch {
                        choice: c,
                        branch,
                        def,
                    }));
                }
            }
            Field::Toggle { path: t, .. } if under(t).is_some() => {
                out.push(Gate::Item(Item::Toggle(t)));
            }
            _ => {}
        }
    }
    for (block, moods) in MOODS {
        if item(block).is_none() && under(block).is_some() {
            out.push(Gate::Mood { block, moods });
        }
    }
    if let Field::Color {
        path, follow: true, ..
    } = field
    {
        out.push(Gate::Unfollowed(path));
    }
    out
}

pub static FIELDS: &[Field] = &[
    Field::Number {
        path: "seed",
        min: 0,
        max: 4294967295,
        def: 0,
    },
    Field::Choice {
        path: "background",
        branches: &["trihex", "summit", "treeline", "halfpipe"],
        def: "trihex",
    },
    Field::Enum {
        path: "background.trihex.motion",
        values: &["STATIC", "SCAN", "LIGHTS", "CLOSEOPEN"],
        def: "STATIC",
    },
    Field::Enum {
        path: "background.trihex.image",
        values: &["NONE", "STARFIELD"],
        def: "NONE",
    },
    Field::Enum {
        path: "background.summit.snow",
        values: &["FLURRY", "NO_SNOW", "BLIZZARD"],
        def: "FLURRY",
    },
    Field::Enum {
        path: "background.treeline.snow",
        values: &["FLURRY", "NO_SNOW", "BLIZZARD"],
        def: "FLURRY",
    },
    Field::Enum {
        path: "background.halfpipe.snow",
        values: &["FLURRY", "NO_SNOW", "BLIZZARD"],
        def: "FLURRY",
    },
    Field::Choice {
        path: "icon",
        branches: &["hexatri", "ship", "punk", "park", "local"],
        def: "hexatri",
    },
    Field::Enum {
        path: "icon.hexatri.motion",
        values: &["ROTATE", "STATIC"],
        def: "ROTATE",
    },
    Field::Enum {
        path: "icon.punk.rider.gear",
        values: &["BOARD", "CROSSED_SKIS"],
        def: "BOARD",
    },
    Field::Number {
        path: "icon.punk.rider.spin_rpm",
        min: 0,
        max: 30,
        def: 8,
    },
    Field::Flag {
        path: "icon.punk.rider.counter_clockwise",
    },
    Field::Enum {
        path: "icon.punk.rider.motion",
        values: &["STILL", "BOB", "SWAY"],
        def: "STILL",
    },
    Field::Number {
        path: "icon.punk.rider.bpm",
        min: 40,
        max: 200,
        def: 96,
    },
    Field::Flag {
        path: "icon.punk.crest_wave",
    },
    Field::Flag {
        path: "icon.punk.rainbow_flow",
    },
    Field::Flag {
        path: "icon.punk.chatter",
    },
    Field::Enum {
        path: "icon.punk.eyes",
        values: &["STILL", "POP"],
        def: "STILL",
    },
    Field::Enum {
        path: "icon.park.rider.gear",
        values: &["BOARD", "CROSSED_SKIS"],
        def: "BOARD",
    },
    Field::Number {
        path: "icon.park.rider.spin_rpm",
        min: 0,
        max: 30,
        def: 8,
    },
    Field::Flag {
        path: "icon.park.rider.counter_clockwise",
    },
    Field::Enum {
        path: "icon.park.rider.motion",
        values: &["STILL", "BOB", "SWAY"],
        def: "STILL",
    },
    Field::Number {
        path: "icon.park.rider.bpm",
        min: 40,
        max: 200,
        def: 96,
    },
    Field::Flag {
        path: "icon.park.pompom",
    },
    Field::Flag {
        path: "icon.park.lens_flow",
    },
    Field::Flag {
        path: "icon.park.glint",
    },
    Field::Flag {
        path: "icon.park.breath",
    },
    Field::Color {
        path: "icon.park.beanie",
        def: "#e63946",
        follow: true,
    },
    Field::Enum {
        path: "icon.local.rider.gear",
        values: &["BOARD", "CROSSED_SKIS"],
        def: "BOARD",
    },
    Field::Number {
        path: "icon.local.rider.spin_rpm",
        min: 0,
        max: 30,
        def: 8,
    },
    Field::Flag {
        path: "icon.local.rider.counter_clockwise",
    },
    Field::Enum {
        path: "icon.local.rider.motion",
        values: &["STILL", "BOB", "SWAY"],
        def: "STILL",
    },
    Field::Number {
        path: "icon.local.rider.bpm",
        min: 40,
        max: 200,
        def: 96,
    },
    Field::Flag {
        path: "icon.local.beard_wind",
    },
    Field::Flag {
        path: "icon.local.frost",
    },
    Field::Flag {
        path: "icon.local.glint",
    },
    Field::Flag {
        path: "icon.local.breath",
    },
    Field::Color {
        path: "zine.spot",
        def: "#e63946",
        follow: false,
    },
    Field::Toggle {
        path: "overlay.matrix",
        def: false,
    },
    Field::Number {
        path: "overlay.matrix.angle",
        min: 0,
        max: 360,
        def: 0,
    },
    Field::Color {
        path: "overlay.matrix.color",
        def: "#395e53b3",
        follow: false,
    },
];

/// The proto enum each field corresponds to. Only the *names* live here --
/// the values come from FIELDS, so the declared values and drift test cannot
/// disagree.
#[cfg(test)]
const ENUM_PROTO_NAMES: &[(&str, &str)] = &[
    (
        "background.trihex.motion",
        ".wallpaper.studio.svg.Trihex.Motion",
    ),
    (
        "background.trihex.image",
        ".wallpaper.studio.svg.Trihex.Image",
    ),
    ("background.summit.snow", ".wallpaper.studio.svg.Snow"),
    ("background.treeline.snow", ".wallpaper.studio.svg.Snow"),
    ("background.halfpipe.snow", ".wallpaper.studio.svg.Snow"),
    (
        "icon.hexatri.motion",
        ".wallpaper.studio.svg.Hexatri.Motion",
    ),
    ("icon.punk.rider.gear", ".wallpaper.studio.svg.Rider.Gear"),
    (
        "icon.punk.rider.motion",
        ".wallpaper.studio.svg.Rider.Motion",
    ),
    ("icon.park.rider.gear", ".wallpaper.studio.svg.Rider.Gear"),
    (
        "icon.park.rider.motion",
        ".wallpaper.studio.svg.Rider.Motion",
    ),
    ("icon.local.rider.gear", ".wallpaper.studio.svg.Rider.Gear"),
    (
        "icon.local.rider.motion",
        ".wallpaper.studio.svg.Rider.Motion",
    ),
    ("icon.punk.eyes", ".wallpaper.studio.svg.Punk.Eyes"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use prost::Message;
    use prost_types::{DescriptorProto, FileDescriptorSet};
    use std::collections::{BTreeMap, BTreeSet};

    type Enums = BTreeMap<String, Vec<String>>;

    /// What the form declares, one `(path, proto name, values)` per enum
    /// control. Keyed by path, not proto name: several paths share one proto
    /// enum, and each path's copy of the values has to be checked.
    fn declared() -> Vec<(&'static str, &'static str, Vec<String>)> {
        FIELDS
            .iter()
            .filter_map(|f| {
                let Field::Enum { path, values, .. } = f else {
                    return None;
                };
                let name = ENUM_PROTO_NAMES
                    .iter()
                    .find(|(p, _)| p == path)
                    .map_or("UNMAPPED", |(_, n)| *n);
                Some((
                    *path,
                    name,
                    values.iter().map(|v| (*v).to_string()).collect(),
                ))
            })
            .collect()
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
        let set = FileDescriptorSet::decode(wallpaper_studio_svg::params::DESCRIPTOR)
            .expect("wallpaper_studio_svg::params::DESCRIPTOR is a FileDescriptorSet");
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
    fn compare(declared: &[(&str, &str, Vec<String>)], found: &Enums) -> Vec<String> {
        // Zero enums parsed is indistinguishable from zero drift, so refuse to
        // report success on a descriptor we plainly failed to read.
        if found.is_empty() {
            return vec!["parsed no enums -- the descriptor was unreadable, not clean".into()];
        }
        let mut problems = Vec::new();
        // a declared name the schema lacks is never reached by the loop below
        for (path, name, _) in declared {
            if !found.contains_key(*name) {
                problems.push(format!(
                    "{path} ({name}): src/schema.rs names an enum the schema does not have"
                ));
            }
        }
        for (name, values) in found {
            let copies: Vec<_> = declared.iter().filter(|(_, n, _)| n == name).collect();
            if copies.is_empty() {
                problems.push(format!(
                    "{name}: the schema has this enum; src/schema.rs does not declare it"
                ));
            }
            for (path, _, want) in copies {
                for v in values {
                    if !want.contains(v) {
                        problems.push(format!(
                            "{path} ({name}).{v}: in parameters.proto, not offered by the form"
                        ));
                    }
                }
                // the reverse direction: a value the form offers that upstream
                // removed would render a control the renderer rejects
                for d in want {
                    if !values.contains(d) {
                        problems.push(format!(
                            "{path} ({name}).{d}: offered by the form, not in parameters.proto"
                        ));
                    }
                }
            }
        }
        problems
    }

    type Paths = (BTreeSet<String>, BTreeSet<String>);

    /// The renderer's own idea of the config: `(leaves, branches)`. A leaf is a
    /// scalar or enum field; a branch is a real `oneof` member. A proto3
    /// `optional` field also sets `oneof_index`, but into a one-member synthetic
    /// oneof, so it is a leaf, not a choice.
    fn descriptor_paths() -> Paths {
        let set = FileDescriptorSet::decode(wallpaper_studio_svg::params::DESCRIPTOR)
            .expect("wallpaper_studio_svg::params::DESCRIPTOR is a FileDescriptorSet");
        let mut messages = BTreeMap::new();
        for file in &set.file {
            collect(
                &format!(".{}", file.package()),
                &file.message_type,
                &mut messages,
            );
        }
        fn collect<'a>(
            prefix: &str,
            ms: &'a [DescriptorProto],
            out: &mut BTreeMap<String, &'a DescriptorProto>,
        ) {
            for m in ms {
                let name = format!("{prefix}.{}", m.name());
                collect(&name, &m.nested_type, out);
                out.insert(name, m);
            }
        }
        fn visit(
            prefix: &str,
            m: &DescriptorProto,
            messages: &BTreeMap<String, &DescriptorProto>,
            out: &mut Paths,
        ) {
            for f in &m.field {
                // `output` is where the render goes, not something the form sets
                if prefix.is_empty() && f.name() == "output" {
                    continue;
                }
                let path = if prefix.is_empty() {
                    f.name().to_string()
                } else {
                    format!("{prefix}.{}", f.name())
                };
                if f.oneof_index.is_some() && !f.proto3_optional() {
                    out.1.insert(path.clone());
                }
                if f.r#type() == prost_types::field_descriptor_proto::Type::Message {
                    let sub = messages
                        .get(f.type_name())
                        .unwrap_or_else(|| panic!("{path}: no message {}", f.type_name()));
                    visit(&path, sub, messages, out);
                } else {
                    out.0.insert(path);
                }
            }
        }
        let root = messages
            .get(".wallpaper.studio.svg.Parameters")
            .expect("the descriptor has .wallpaper.studio.svg.Parameters");
        let mut out = Paths::default();
        visit("", root, &messages, &mut out);
        out
    }

    /// What the form offers, in the same two sets.
    fn form_paths() -> Paths {
        let (mut leaves, mut branches) = Paths::default();
        for f in FIELDS {
            match f {
                Field::Number { path, .. }
                | Field::Enum { path, .. }
                | Field::Flag { path, .. }
                | Field::Color { path, .. } => {
                    leaves.insert((*path).to_string());
                }
                Field::Choice {
                    path, branches: bs, ..
                } => {
                    branches.extend(bs.iter().map(|b| format!("{path}.{b}")));
                }
                Field::Toggle { path, .. } => {
                    branches.insert((*path).to_string());
                }
            }
        }
        (leaves, branches)
    }

    #[test]
    fn gates_follow_the_path() {
        let g = |p: &str| gates(FIELDS.iter().find(|f| f.path() == p).unwrap());
        assert_eq!(g("seed"), vec![]);
        let punk = Item::Branch {
            choice: "icon",
            branch: "punk",
            def: "hexatri",
        };
        assert_eq!(g("icon.punk.rider.gear"), vec![Gate::Item(punk)]);
        assert_eq!(
            g("overlay.matrix.angle"),
            vec![Gate::Item(Item::Toggle("overlay.matrix"))]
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
                Gate::Item(Item::Branch {
                    choice: "icon",
                    branch: "park",
                    def: "hexatri"
                }),
                Gate::Unfollowed("icon.park.beanie"),
            ]
        );
    }

    #[test]
    fn a_moods_key_names_its_item_or_none_for_a_block() {
        assert_eq!(
            item("icon.punk"),
            Some(Item::Branch {
                choice: "icon",
                branch: "punk",
                def: "hexatri"
            })
        );
        assert_eq!(item("overlay.matrix"), Some(Item::Toggle("overlay.matrix")));
        assert_eq!(item("zine"), None);
        // a prefix of a branch is not the branch
        assert_eq!(item("icon.pun"), None);
        assert_eq!(item("icon.punk").unwrap().path(), "icon.punk");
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
        let declared = [("p", ".a.B", vec!["X".into()])];
        let problems = compare(&declared, &found);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains(".a.C"), "{}", problems[0]);
    }

    /// A declared copy whose proto name the schema does not have (a typo in
    /// ENUM_PROTO_NAMES, or an unmapped path) must be reported, not skipped.
    #[test]
    fn compare_reports_a_declared_enum_the_schema_lacks() {
        let mut found = Enums::new();
        found.insert(".a.B".into(), vec!["X".into()]);
        let declared = [
            ("p", ".a.B", vec!["X".into()]),
            ("q", ".a.Typo", vec!["X".into()]),
        ];
        let problems = compare(&declared, &found);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(
            problems[0].contains("q (.a.Typo)") && problems[0].contains("does not have"),
            "{}",
            problems[0]
        );
    }

    /// Several paths share one proto enum; a wrong copy at a later path must
    /// not be hidden by a right copy at an earlier one.
    #[test]
    fn compare_reports_a_wrong_copy_of_a_shared_enum() {
        let mut found = Enums::new();
        found.insert(".a.E".into(), vec!["X".into(), "Y".into()]);
        let declared = [
            ("p1", ".a.E", vec!["X".into(), "Y".into()]),
            ("p2", ".a.E", vec!["X".into()]),
        ];
        let problems = compare(&declared, &found);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(
            problems[0].contains("p2") && problems[0].contains("Y"),
            "{}",
            problems[0]
        );
    }

    fn diff(what: &str, a: &BTreeSet<String>, b: &BTreeSet<String>, out: &mut Vec<String>) {
        for p in a.difference(b) {
            out.push(format!("{p}: {what}"));
        }
    }

    #[test]
    fn every_renderer_field_has_a_control() {
        let (rl, rb) = descriptor_paths();
        let (fl, fb) = form_paths();
        let mut problems = Vec::new();
        diff("a renderer field, no control", &rl, &fl, &mut problems);
        diff("a control, no renderer field", &fl, &rl, &mut problems);
        diff(
            "a renderer oneof branch, not offered",
            &rb,
            &fb,
            &mut problems,
        );
        diff(
            "a branch or toggle offered, not in the renderer",
            &fb,
            &rb,
            &mut problems,
        );
        assert!(problems.is_empty(), "drift:\n  {}", problems.join("\n  "));
    }

    #[test]
    fn the_synthetic_oneof_is_not_a_branch() {
        let (leaves, branches) = descriptor_paths();
        assert!(leaves.contains("icon.punk.rider.spin_rpm"));
        assert!(
            !branches.contains("icon.punk.rider.spin_rpm"),
            "{branches:?}"
        );
    }

    #[test]
    fn every_catalogue_row_names_a_form_item_and_back() {
        let (_, branches) = form_paths();
        let mut problems = Vec::new();
        for (k, _) in MOODS {
            let prefix = format!("{k}.");
            if !branches.contains(*k) && !FIELDS.iter().any(|f| f.path().starts_with(&prefix)) {
                problems.push(format!(
                    "{k}: a MOODS key, no form branch or field under it"
                ));
            }
        }
        for b in &branches {
            if !MOODS.iter().any(|(k, _)| k == b) {
                problems.push(format!("{b}: a form branch, no MOODS row"));
            }
        }
        assert!(problems.is_empty(), "drift:\n  {}", problems.join("\n  "));
    }
}

pub fn visible<'a>(
    field: &Field,
    selected: impl Fn(&str) -> Option<&'a str>,
    follows: impl Fn(&str) -> bool,
) -> bool {
    let on = |i| match i {
        Item::Branch {
            choice,
            branch,
            def,
        } => selected(choice).unwrap_or(def) == branch,
        Item::Toggle(path) => selected(path).is_some(),
    };
    gates(field).iter().all(|gate| match gate {
        Gate::Item(i) => on(*i),
        Gate::Mood { moods, .. } => rows_with(moods).filter_map(item).any(&on),
        Gate::Unfollowed(path) => !follows(path),
    })
}

#[cfg(test)]
mod visibility_tests {
    use super::*;

    #[test]
    fn semantic_visibility() {
        let field = |key: &str| FIELDS.iter().find(|f| f.path() == key).unwrap();
        let motion = field("icon.hexatri.motion");
        assert!(visible(motion, |_| None, |_| false));
        assert!(!visible(
            motion,
            |k| (k == "icon").then_some("ship"),
            |_| false
        ));
        let park = |k: &str| (k == "icon").then_some("park");
        assert!(visible(field("icon.park.beanie"), park, |_| false));
        assert!(!visible(field("icon.park.beanie"), park, |_| true));
    }
}
