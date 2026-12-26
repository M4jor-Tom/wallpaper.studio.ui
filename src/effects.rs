//! Patch-only dependencies. Any one active consumer can make a target useful.
//! These rules never hide Design controls and never depend on a simulated reading.
use crate::mapping::{Cable, Mapping};
use crate::path;
use crate::schema::{self, FIELDS, Field};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Serialize)]
pub enum When {
    Not(&'static str),
    On,
    PositiveInteger,
    VisibleInk,
}

/// Shared by the resolver and the picker. Rider dependencies are relative to
/// the head, not the mood tab. A new rider inherits motion and spin semantics.
pub fn consumers(target: &str) -> Vec<(String, When)> {
    use When::*;
    if let Some(head) = target.strip_suffix(".rider.counter_clockwise") {
        return vec![(format!("{head}.rider.spin_rpm"), PositiveInteger)];
    }
    if let Some(head) = target.strip_suffix(".rider.bpm") {
        let flags: &[&str] = match head {
            "icon.punk" => &["crest_wave", "rainbow_flow", "chatter"],
            "icon.park" => &["pompom", "lens_flow", "glint", "breath"],
            "icon.local" => &["beard_wind", "frost", "glint", "breath"],
            _ => &[],
        };
        let mut inputs = vec![(format!("{head}.rider.motion"), Not("STILL"))];
        inputs.extend(flags.iter().map(|f| (format!("{head}.{f}"), On)));
        if head == "icon.punk" {
            inputs.push((format!("{head}.eyes"), Not("STILL")));
        }
        return inputs;
    }
    match target {
        "seed" => vec![
            ("background".into(), Not("halfpipe")),
            ("background.halfpipe.snow".into(), Not("NO_SNOW")),
            ("overlay.matrix.color".into(), VisibleInk),
        ],
        "overlay.matrix.angle" => vec![("overlay.matrix.color".into(), VisibleInk)],
        _ => vec![],
    }
}

impl When {
    fn accepts(&self, value: &Value) -> bool {
        match self {
            Self::Not(off) => value.as_str().is_some_and(|s| s != *off),
            Self::On => value.as_bool() == Some(true),
            Self::PositiveInteger => value.as_f64().is_some_and(|n| n.round() > 0.),
            Self::VisibleInk => value.as_str().is_some_and(|s| {
                wallpaper_studio_svg::color::hex_rgba(s).is_ok_and(|(_, alpha)| alpha > 0.)
            }),
        }
    }

    fn possible(&self, cable: &Cable) -> bool {
        cable.overrides.values().any(|v| self.accepts(v))
            || match &cable.map {
                Mapping::Threshold { stops } => stops.iter().any(|s| self.accepts(&s.value)),
                Mapping::Range { out } => out.iter().any(|n| self.accepts(&json!(n))),
                Mapping::ColorRamp { stops } => stops.iter().any(|s| self.accepts(&json!(s.value))),
            }
    }
}

pub(crate) fn useful(
    target: &str,
    design: &Value,
    selectors: &BTreeMap<&'static str, &'static str>,
    cables: &BTreeMap<String, Cable>,
) -> bool {
    let inputs = consumers(target);
    inputs.is_empty()
        || inputs.iter().any(|(path, when)| {
            let field = FIELDS
                .iter()
                .find(|f| f.path() == path)
                .expect("effect input in schema");
            if !schema::visible(field, |p| selectors.get(p).copied(), |_| false) {
                return false;
            }
            if cables.get(path).is_some_and(|c| when.possible(c)) {
                return true;
            }
            let value = path::at_path(design, path);
            let default = match field {
                Field::Choice { def, .. } => {
                    return when
                        .accepts(&json!(selectors.get(path.as_str()).copied().unwrap_or(def)));
                }
                Field::Enum { def, .. } | Field::Color { def, .. } => json!(def),
                Field::Number { def, .. } => json!(def),
                Field::Flag { .. } => Value::Bool(false),
                Field::Toggle { .. } => {
                    unreachable!("structural toggles are covered by Design gates")
                }
            };
            when.accepts(value.unwrap_or(&default))
        })
}
