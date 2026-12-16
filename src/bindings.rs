//! A project stores only Design and cables; readings belong to one resolve call.

use crate::cfg::{self, Form};
use crate::schema::{FIELDS, Field};
use bgsvg::color::{hex_rgb, hex_rgba, mix};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub version: u32,
    pub design: Value,
    pub size: [u32; 2],
    pub cables: BTreeMap<String, Cable>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cable {
    pub source: Source,
    pub map: Mapping,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounds: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub overrides: BTreeMap<BatteryState, Value>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Battery,
    Cpu,
    Ram,
    Gpu,
    Upload,
    Download,
    Temperature,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum BatteryState {
    OnBattery,
    Plugged,
    NoBattery,
}

#[derive(Clone, Debug, Default)]
pub struct Samples {
    pub battery_state: Option<BatteryState>,
    pub battery_charge: Option<f64>,
    pub cpu: Option<f64>,
    pub ram: Option<f64>,
    pub gpu: Option<f64>,
    pub upload: Option<f64>,
    pub download: Option<f64>,
    pub temperature: Option<f64>,
}

impl Samples {
    fn reading(&self, source: Source) -> Option<f64> {
        match source {
            Source::Battery if self.battery_state == Some(BatteryState::NoBattery) => None,
            Source::Battery => self.battery_charge,
            Source::Cpu => self.cpu,
            Source::Ram => self.ram,
            Source::Gpu => self.gpu,
            Source::Upload => self.upload,
            Source::Download => self.download,
            Source::Temperature => self.temperature,
        }
        .filter(|x| x.is_finite())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Mapping {
    Range { out: [f64; 2] },
    ColorRamp { stops: Vec<Stop<String>> },
    Threshold { stops: Vec<Stop<Value>> },
}

/// Positions are fractions of the cable's clamped input range, not sensor units.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stop<T> {
    pub at: f64,
    pub value: T,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Fallback {
    Inactive,
    NoEffect,
    Unavailable,
}

#[derive(Debug)]
pub struct CableResult {
    pub reading: Option<f64>,
    pub battery_state: Option<BatteryState>,
    pub mapped: Option<Value>,
    pub reason: Option<Fallback>,
}

#[derive(Debug)]
pub struct Resolved {
    pub scene: Value,
    pub cables: BTreeMap<String, CableResult>,
}

fn bounds(cable: &Cable) -> Result<[f64; 2], String> {
    let b = match cable.source {
        Source::Upload | Source::Download | Source::Temperature => {
            cable.bounds.ok_or("missing input bounds")?
        }
        _ => {
            if cable.bounds.is_some_and(|b| b != [0., 100.]) {
                return Err("percent bounds must be 0–100".into());
            }
            [0., 100.]
        }
    };
    if !(b[0].is_finite() && b[1].is_finite() && b[0] < b[1]) {
        return Err("bounds must be finite and increasing".into());
    }
    Ok(b)
}

fn fraction(x: f64, [lo, hi]: [f64; 2]) -> f64 {
    let x = x.clamp(lo, hi);
    if (hi - lo).is_infinite() {
        // Both limits can be finite without their difference fitting in f64.
        (x * 0.5 - lo * 0.5) / (hi * 0.5 - lo * 0.5)
    } else {
        (x - lo) / (hi - lo)
    }
}

fn map_range(x: f64, [lo, hi]: [f64; 2], [a, b]: [f64; 2]) -> f64 {
    if x <= lo {
        return a;
    }
    if x >= hi {
        return b;
    }
    if (b - a).is_infinite() {
        let t = fraction(x, [lo, hi]);
        return a * (1. - t) + b * t;
    }
    let span = hi - lo;
    let scaled = (x - lo) * (b - a);
    // Divide last: normalizing 58/100 first loses the 14.5 tie on 0–25 RPM.
    let n = if scaled.is_normal() && span.is_finite() {
        a + scaled / span
    } else {
        a + fraction(x, [lo, hi]) * (b - a)
    };
    n.clamp(a.min(b), a.max(b))
}

fn positions<T>(stops: &[Stop<T>]) -> Result<(), String> {
    if stops.is_empty()
        || stops.iter().any(|s| !(0.0..=1.0).contains(&s.at))
        || stops.windows(2).any(|p| p[0].at >= p[1].at)
    {
        return Err("stops must be strictly increasing positions in 0–1".into());
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Target<'a> {
    Scene(&'a Field),
    CssNumber,
    CssColor,
}

fn validate_color(target: Target<'_>, color: &str) -> Result<(), String> {
    if matches!(target, Target::CssColor) && color.trim() != color {
        return Err("expected a hex color without surrounding whitespace".into());
    }
    if target.alpha() {
        hex_rgba(color).map(drop)
    } else {
        hex_rgb(color).map(drop)
    }
}

fn validate_value(target: Target<'_>, value: &Value) -> Result<(), String> {
    let valid = match target {
        Target::CssNumber => value.as_f64().is_some_and(f64::is_finite),
        Target::Scene(field @ Field::Number { min, max, .. }) => value.as_f64().is_some_and(|n| {
            (*min as f64..=*max as f64).contains(&n)
                && (!field.integral() || value.as_i64().is_some())
        }),
        Target::CssColor | Target::Scene(Field::Color { .. }) => {
            return validate_color(target, value.as_str().ok_or("expected a color")?);
        }
        Target::Scene(Field::Enum { values, .. }) => {
            value.as_str().is_some_and(|s| values.contains(&s))
        }
        Target::Scene(Field::Flag { .. }) => value.is_boolean(),
        _ => false,
    };
    if valid {
        Ok(())
    } else {
        Err(format!("invalid target value: {value}"))
    }
}

impl Target<'_> {
    fn alpha(self) -> bool {
        matches!(self, Self::CssColor)
            || matches!(self, Self::Scene(Field::Color { def, .. }) if def.len() == 9)
    }
}

impl Mapping {
    fn validate(&self, target: Target<'_>) -> Result<(), String> {
        match (self, target) {
            (Self::Range { out }, Target::CssNumber) if out.iter().all(|n| n.is_finite()) => Ok(()),
            (Self::Range { out }, Target::Scene(Field::Number { min, max, .. }))
                if out.iter().all(|n| (*min as f64..=*max as f64).contains(n)) =>
            {
                Ok(())
            }
            (Self::ColorRamp { stops }, Target::CssColor | Target::Scene(Field::Color { .. })) => {
                positions(stops)?;
                if stops.len() < 2 {
                    return Err("a color ramp needs two or more stops".into());
                }
                stops
                    .iter()
                    .try_for_each(|s| validate_color(target, &s.value))
            }
            (
                Self::Threshold { stops },
                Target::CssNumber | Target::Scene(Field::Flag { .. } | Field::Enum { .. }),
            ) => {
                positions(stops)?;
                if stops[0].at != 0. {
                    return Err("thresholds must start at zero".into());
                }
                stops
                    .iter()
                    .try_for_each(|s| validate_value(target, &s.value))
            }
            _ => Err("wrong mapping kind or output range for target".into()),
        }
    }

    fn apply(&self, target: Target<'_>, x: f64, bounds: [f64; 2]) -> Value {
        match self {
            Self::Range { out } => {
                let n = map_range(x, bounds, *out);
                if matches!(target, Target::Scene(field) if field.integral()) {
                    json!(n.round() as i64)
                } else {
                    json!(n)
                }
            }
            Self::Threshold { stops } => {
                let t = fraction(x, bounds);
                stops[stops.partition_point(|s| s.at <= t) - 1]
                    .value
                    .clone()
            }
            Self::ColorRamp { stops } => {
                let t = fraction(x, bounds);
                let end = stops.partition_point(|s| s.at <= t);
                if end == 0 {
                    return json!(stops[0].value);
                }
                if end == stops.len() {
                    return json!(stops[end - 1].value);
                }
                let (a, b) = (&stops[end - 1], &stops[end]);
                let f = fraction(t, [a.at, b.at]);
                let (rgb_a, alpha_a) = hex_rgba(&a.value).expect("validated stop");
                let (rgb_b, alpha_b) = hex_rgba(&b.value).expect("validated stop");
                let rgb = mix(&rgb_a, &rgb_b, f);
                if a.value.trim().len() == 9 || b.value.trim().len() == 9 {
                    let alpha =
                        ((alpha_a + (alpha_b - alpha_a) * f) * 255.).round_ties_even() as u8;
                    json!(format!("{rgb}{alpha:02x}"))
                } else {
                    json!(rgb)
                }
            }
        }
    }
}

/// Feed just the selected branches/toggles into the same gates as Design.
/// Missing choices keep their schema defaults; follow checkboxes intentionally
/// stay absent: the cable, not the picker, supplies the temporary color.
fn selectors(design: &Value) -> Form {
    FIELDS
        .iter()
        .filter_map(|field| {
            let path = field.path();
            let node = cfg::at_path(design, path)?;
            let selected = match field {
                Field::Choice { branches, .. } => {
                    *branches.iter().find(|b| node[**b].is_object())?
                }
                Field::Toggle { .. } if node.is_object() => "on",
                _ => return None,
            };
            Some((path.into(), selected.into()))
        })
        .collect()
}

impl Cable {
    /// Resolve a standalone number or hex color without constructing a scene.
    /// Absence removes the custom property, allowing the author's CSS fallback.
    pub fn css_value(&self, samples: &Samples) -> Result<Option<String>, String> {
        let target = match self.map {
            Mapping::ColorRamp { .. } => Target::CssColor,
            Mapping::Range { .. } | Mapping::Threshold { .. } => Target::CssNumber,
        };
        match resolve_one(target, self, samples, None)?.mapped {
            None => Ok(None),
            Some(Value::Number(n)) => Ok(Some(n.to_string())),
            Some(Value::String(hex)) => Ok(Some(hex.to_ascii_lowercase())),
            _ => Err("expected a CSS number or color".into()),
        }
    }
}

fn resolve_one(
    target: Target<'_>,
    cable: &Cable,
    samples: &Samples,
    inactive: Option<Fallback>,
) -> Result<CableResult, String> {
    let bounds = bounds(cable)?;
    cable.map.validate(target)?;
    if !cable.overrides.is_empty() && cable.source != Source::Battery {
        return Err("state overrides require a battery source".into());
    }
    for value in cable.overrides.values() {
        validate_value(target, value)?;
    }
    let reading = samples.reading(cable.source);
    let battery_state = if cable.source == Source::Battery {
        samples.battery_state
    } else {
        None
    };
    let (mapped, reason) = if inactive.is_none() {
        let mapped = battery_state
            .and_then(|s| cable.overrides.get(&s).cloned())
            .or_else(|| reading.map(|x| cable.map.apply(target, x, bounds)));
        let reason = mapped.is_none().then_some(Fallback::Unavailable);
        (mapped, reason)
    } else {
        (None, inactive)
    };
    Ok(CableResult {
        reading,
        battery_state,
        mapped,
        reason,
    })
}

pub fn validate_size([w, h]: [u32; 2]) -> Result<(), String> {
    if w.min(h) == 0 || w.max(h) > 32768 || u64::from(w.max(h)) > 64 * u64::from(w.min(h)) {
        return Err("size must be 1–32768 per side with aspect ratio at most 64:1".into());
    }
    Ok(())
}

pub fn resolve(project: &Project, samples: &Samples) -> Result<Resolved, String> {
    if project.version != 1 {
        return Err(format!("unsupported project version {}", project.version));
    }
    validate_size(project.size)?;
    let (params, _) =
        bgsvg::load(&project.design.to_string()).map_err(|e| format!("Design: {e}"))?;
    // Use the generator's canonical values for numeric enums and quoted numbers.
    let design = serde_json::to_value(params).map_err(|e| e.to_string())?;
    let selectors = selectors(&project.design);
    let mut scene = project.design.clone();
    let mut cables = BTreeMap::new();
    for (path, cable) in &project.cables {
        let field = FIELDS
            .iter()
            .find(|f| f.path() == path && f.bindable())
            .ok_or_else(|| format!("{path}: not a visual target"))?;
        let inactive = if !cfg::visible(field, &selectors) {
            Some(Fallback::Inactive)
        } else if !crate::effects::useful(path, &design, &selectors, &project.cables) {
            Some(Fallback::NoEffect)
        } else {
            None
        };
        let result = resolve_one(Target::Scene(field), cable, samples, inactive)
            .map_err(|e| format!("{path}: {e}"))?;
        if let Some(value) = &result.mapped {
            cfg::set(&mut scene, path, value.clone());
        }
        cables.insert(path.clone(), result);
    }
    if scene != project.design {
        bgsvg::load(&scene.to_string()).map_err(|e| e.to_string())?;
    }
    Ok(Resolved { scene, cables })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SPIN: &str = "icon.punk.rider.spin_rpm";

    #[test]
    fn example_resolves_from_design_on_every_sample() {
        let project: Project = serde_json::from_value(json!({
            "version":1, "design":{"icon":{"punk":{}}}, "size":[1920,1080],
            "cables":{(SPIN):{"source":"cpu","map":{"kind":"range","out":[2,24]}}}
        }))
        .unwrap();
        let sample = Samples {
            cpu: Some(50.0),
            ..Samples::default()
        };
        let resolved = resolve(&project, &sample).unwrap();
        assert_eq!(resolved.scene["icon"]["punk"]["rider"]["spin_rpm"], 13);
        assert_eq!(
            resolve(&project, &Samples::default()).unwrap().scene,
            json!({"icon":{"punk":{}}})
        );
    }
    fn project(design: Value, cables: Value) -> Project {
        serde_json::from_value(
            json!({"version":1,"design":design,"size":[800,600],"cables":cables}),
        )
        .unwrap()
    }

    fn range(source: &str, out: [i64; 2]) -> Value {
        json!({"source":source,"map":{"kind":"range","out":out}})
    }
    fn ramp(source: &str, colors: [&str; 2]) -> Value {
        json!({"source":source,"map":{"kind":"color_ramp","stops":[{"at":0,"value":colors[0]},{"at":1,"value":colors[1]}]}})
    }
    fn threshold(value: Value) -> Value {
        json!({"source":"cpu","map":{"kind":"threshold","stops":[{"at":0,"value":value}]}})
    }

    #[test]
    fn css_uses_the_same_ramps_without_a_scene() {
        let cable: Cable = serde_json::from_value(ramp("battery", ["#ff0000", "#00ff00"])).unwrap();
        let mut sample = Samples::default();
        assert_eq!(cable.css_value(&sample).unwrap(), None);
        sample.battery_charge = Some(50.);
        assert_eq!(
            cable.css_value(&sample).unwrap().as_deref(),
            Some("#808000")
        );
        let project = project(
            json!({"overlay":{"matrix":{}}}),
            json!({"overlay.matrix.color":cable}),
        );
        assert_eq!(
            resolve(&project, &sample).unwrap().scene["overlay"]["matrix"]["color"],
            cable.css_value(&sample).unwrap().unwrap()
        );
        sample.battery_state = Some(BatteryState::NoBattery);
        assert_eq!(cable.css_value(&sample).unwrap(), None);
    }

    #[test]
    fn css_colors_are_strict_even_on_unused_branches() {
        let mut cable: Cable =
            serde_json::from_value(ramp("battery", [" #ff0000", "#00ff00"])).unwrap();
        assert!(cable.css_value(&Samples::default()).is_err());
        cable = serde_json::from_value(ramp("battery", ["#ff0000", "#00ff00"])).unwrap();
        cable
            .overrides
            .insert(BatteryState::Plugged, json!("#123456 "));
        assert!(cable.css_value(&Samples::default()).is_err());
    }

    #[test]
    fn css_numbers_are_continuous_or_stepped_and_never_arbitrary_text() {
        let sample = Samples {
            cpu: Some(50.),
            ..Samples::default()
        };
        let numeric: Cable = serde_json::from_value(range("cpu", [1, 0])).unwrap();
        assert_eq!(numeric.css_value(&sample).unwrap().as_deref(), Some("0.5"));
        let mut steps: Cable = serde_json::from_value(json!({"source":"cpu","map":{"kind":"threshold","stops":[{"at":0,"value":0},{"at":0.5,"value":1}]}})).unwrap();
        assert_eq!(steps.css_value(&sample).unwrap().as_deref(), Some("1"));
        steps.source = Source::Battery;
        steps
            .overrides
            .insert(BatteryState::Plugged, json!("0;color:red"));
        assert!(steps.css_value(&Samples::default()).is_err());
        let bad: Cable = serde_json::from_value(threshold(json!(true))).unwrap();
        assert!(bad.css_value(&sample).is_err());
    }

    #[test]
    fn cpu_to_rpm_rounds_the_mapped_midpoint_once() {
        let p = project(
            json!({"icon":{"punk":{}}}),
            json!({(SPIN):range("cpu",[0,25])}),
        );
        for (cpu, rpm) in [(57.99, 14), (58.0, 15), (58.01, 15)] {
            let sample = Samples {
                cpu: Some(cpu),
                ..Default::default()
            };
            assert_eq!(
                resolve(&p, &sample).unwrap().scene["icon"]["punk"]["rider"]["spin_rpm"],
                rpm
            );
        }
    }

    #[test]
    fn clamped_upload_maps_to_exact_angle_endpoints() {
        let mut cable = range("upload", [360, 0]);
        cable["bounds"] = json!([0, 0.83]);
        let p = project(
            json!({"overlay":{"matrix":{}}}),
            json!({"overlay.matrix.angle":cable}),
        );
        for (upload, angle) in [(-0.1, 360.), (0., 360.), (0.83, 0.), (1., 0.)] {
            let sample = Samples {
                upload: Some(upload),
                ..Default::default()
            };
            assert_eq!(
                resolve(&p, &sample).unwrap().scene["overlay"]["matrix"]["angle"],
                angle
            );
        }
    }

    #[test]
    fn extreme_finite_input_bounds_keep_their_midpoint() {
        for (bounds, midpoint) in [([-f64::MAX, f64::MAX], 0.), ([0., f64::MAX], f64::MAX / 2.)] {
            let mut cable = range("temperature", [0, 30]);
            cable["bounds"] = json!(bounds);
            let p = project(json!({"icon":{"punk":{}}}), json!({(SPIN):cable}));
            let sample = Samples {
                temperature: Some(midpoint),
                ..Default::default()
            };
            assert_eq!(
                resolve(&p, &sample).unwrap().cables[SPIN].mapped,
                Some(json!(15))
            );
        }
    }

    #[test]
    fn absolute_bounds_clamp_and_fan_out_independently() {
        let bpm = "icon.punk.rider.bpm";
        let mut cable = range("temperature", [2, 24]);
        cable["bounds"] = json!([50, 80]);
        let mut other = range("temperature", [40, 200]);
        other["bounds"] = json!([0, 100]);
        let mut p = project(
            json!({"icon":{"punk":{"chatter":true}}}),
            json!({(SPIN):cable,(bpm):other}),
        );
        for (c, spin, beat) in [(40., 2, 104), (65., 13, 144), (95., 24, 192)] {
            let r = resolve(
                &p,
                &Samples {
                    temperature: Some(c),
                    ..Default::default()
                },
            )
            .unwrap();
            assert_eq!(
                r.scene["icon"]["punk"]["rider"],
                json!({"spin_rpm":spin,"bpm":beat})
            );
            assert_eq!(r.cables[SPIN].reading, Some(c));
            assert_eq!(r.cables[SPIN].mapped, Some(json!(spin)));
        }
        for bounds in [
            None,
            Some([3., 3.]),
            Some([8., 7.]),
            Some([f64::NAN, 1.]),
            Some([1., f64::INFINITY]),
        ] {
            p.cables.get_mut(SPIN).unwrap().bounds = bounds;
            assert!(resolve(&p, &Samples::default()).unwrap_err().contains(SPIN));
        }
    }

    #[test]
    fn charge_is_fractional_and_each_state_can_override_it() {
        let mut cable = ramp("battery", ["#000000", "#ffffff"]);
        cable["overrides"] = json!({"PLUGGED":"#0000ff"});
        let mut p = project(
            json!({"icon":{"punk":{}},"zine":{"spot":"#aa0000"}}),
            json!({"zine.spot":cable}),
        );
        let color = |p: &Project, state, charge| {
            let r = resolve(
                p,
                &Samples {
                    battery_state: state,
                    battery_charge: charge,
                    ..Default::default()
                },
            )
            .unwrap();
            r.scene["zine"]["spot"].clone()
        };
        use BatteryState::*;
        assert_eq!(color(&p, Some(OnBattery), Some(62.5)), "#9f9f9f");
        assert_eq!(color(&p, Some(Plugged), Some(62.5)), "#0000ff");
        assert_eq!(color(&p, Some(NoBattery), Some(62.5)), "#aa0000");
        p.cables
            .get_mut("zine.spot")
            .unwrap()
            .overrides
            .extend([(OnBattery, json!("#123456")), (NoBattery, json!("#ffffff"))]);
        assert_eq!(color(&p, Some(OnBattery), None), "#123456");
        assert_eq!(color(&p, Some(NoBattery), None), "#ffffff");
        assert_eq!(color(&p, None, None), "#aa0000");
    }

    #[test]
    fn only_active_design_branches_receive_values() {
        let p = project(
            json!({"icon":{"ship":{}}}),
            json!({(SPIN):range("cpu",[0,30]),"zine.spot":ramp("cpu",["#000000","#ffffff"]),"overlay.matrix.angle":range("cpu",[0,360])}),
        );
        let sample = Samples {
            cpu: Some(50.),
            ..Default::default()
        };
        let r = resolve(&p, &sample).unwrap();
        assert_eq!(r.scene, p.design);
        assert!(
            r.cables
                .values()
                .all(|v| v.reason == Some(Fallback::Inactive))
        );
        let p = project(
            json!({}),
            json!({"icon.hexatri.motion":threshold(json!("STATIC"))}),
        );
        assert_eq!(
            resolve(&p, &sample).unwrap().scene,
            json!({"icon":{"hexatri":{"motion":"STATIC"}}})
        );
        let mut p = project(
            json!({"icon":{"park":{}}}),
            json!({"icon.park.beanie":ramp("cpu",["#000000","#ffffff"])}),
        );
        assert_eq!(
            resolve(&p, &sample).unwrap().scene["icon"]["park"]["beanie"],
            "#808080"
        );
        p.cables.clear();
        assert_eq!(resolve(&p, &sample).unwrap().scene, p.design);
    }

    #[test]
    fn rider_settings_require_a_possible_animation_not_a_current_reading() {
        let bpm = "icon.punk.rider.bpm";
        let ccw = "icon.punk.rider.counter_clockwise";
        let mut p = project(
            json!({"icon":{"punk":{"rider":{"spinRpm":0}}}}),
            json!({(bpm):range("cpu",[80,120]),(ccw):threshold(json!(true))}),
        );
        let sample = Samples {
            cpu: Some(50.),
            ..Default::default()
        };
        assert_eq!(resolve(&p, &sample).unwrap().scene, p.design);
        p.cables.insert(
            SPIN.into(),
            serde_json::from_value(range("gpu", [0, 0])).unwrap(),
        );
        let mut chatter: Cable = serde_json::from_value(threshold(json!(false))).unwrap();
        chatter.source = Source::Battery;
        p.cables.insert("icon.punk.chatter".into(), chatter.clone());
        assert_eq!(resolve(&p, &sample).unwrap().scene, p.design);
        chatter.overrides.insert(BatteryState::Plugged, json!(true));
        p.cables.insert("icon.punk.chatter".into(), chatter);
        p.cables.insert(
            SPIN.into(),
            serde_json::from_value(range("gpu", [20, 0])).unwrap(),
        );
        let r = resolve(&p, &sample).unwrap();
        assert_eq!(r.cables[bpm].mapped, Some(json!(100)));
        assert_eq!(r.cables[ccw].mapped, Some(json!(true)));
    }

    // A renderer change that adds or removes a beat consumer must update the
    // shared declaration, not just keep the picker and resolver in agreement.
    #[test]
    fn beat_eligibility_matches_the_renderer_for_each_head_effect() {
        for head in ["punk", "park", "local"] {
            let prefix = format!("icon.{head}.");
            let bpm = format!("{prefix}rider.bpm");
            for field in FIELDS.iter().filter(|f| f.path().starts_with(&prefix)) {
                let values = match field {
                    Field::Flag { .. } => vec![json!(true)],
                    Field::Enum { values, .. } => values.iter().map(|v| json!(v)).collect(),
                    _ => continue,
                };
                for value in values {
                    let mut design = json!({});
                    cfg::set(&mut design, field.path(), value.clone());
                    let svg = bgsvg::render_to_string(&design.to_string(), 320, 240).unwrap();
                    assert_eq!(
                        crate::effects::useful(
                            &bpm,
                            &design,
                            &selectors(&design),
                            &BTreeMap::new()
                        ),
                        svg.contains("--beat:"),
                        "{} = {value}",
                        field.path()
                    );
                }
            }
        }
    }

    #[test]
    fn an_unseeded_ground_can_get_seeded_snow_or_visible_matrix_rain() {
        let angle = "overlay.matrix.angle";
        let snow = "background.halfpipe.snow";
        let mut p = project(
            json!({"background":{"halfpipe":{"snow":"NO_SNOW"}},
            "overlay":{"matrix":{"color":"#12345600"}}}),
            json!({"seed":range("cpu",[1,10]),(angle):range("cpu",[0,90])}),
        );
        let sample = Samples {
            cpu: Some(100.),
            ..Default::default()
        };
        assert_eq!(resolve(&p, &sample).unwrap().scene, p.design);
        p.cables.insert(
            snow.into(),
            serde_json::from_value(threshold(json!("FLURRY"))).unwrap(),
        );
        assert_eq!(resolve(&p, &sample).unwrap().scene["seed"], 10);
        p.cables.remove(snow);
        p.cables.insert(
            "overlay.matrix.color".into(),
            serde_json::from_value(ramp("ram", ["#ffffff00", "#ffffff80"])).unwrap(),
        );
        let scene = resolve(&p, &sample).unwrap().scene;
        assert_eq!(scene["seed"], 10);
        assert_eq!(scene["overlay"]["matrix"]["angle"], 90.);
    }

    #[test]
    fn named_thresholds_switch_at_the_boundary() {
        let mut snow = threshold(json!("FLURRY"));
        snow["map"]["stops"]
            .as_array_mut()
            .unwrap()
            .push(json!({"at":0.6,"value":"BLIZZARD"}));
        let mut flag = threshold(json!(false));
        flag["map"]["stops"]
            .as_array_mut()
            .unwrap()
            .push(json!({"at":0.5,"value":true}));
        let p = project(
            json!({"background":{"summit":{}},"icon":{"punk":{}}}),
            json!({"background.summit.snow":snow,"icon.punk.chatter":flag}),
        );
        for (x, s, f) in [
            (0., "FLURRY", false),
            (59., "FLURRY", true),
            (60., "BLIZZARD", true),
        ] {
            let r = resolve(
                &p,
                &Samples {
                    cpu: Some(x),
                    ..Default::default()
                },
            )
            .unwrap();
            assert_eq!(r.scene["background"]["summit"]["snow"], s);
            assert_eq!(r.scene["icon"]["punk"]["chatter"], f);
        }
    }

    #[test]
    fn reject_invalid_documents_even_without_a_reading() {
        let mut p = project(json!({}), json!({}));
        p.version = 2;
        assert!(resolve(&p, &Samples::default()).is_err());
        let mut wrong_bounds = range("gpu", [0, 30]);
        wrong_bounds["bounds"] = json!([10, 90]);
        let mut bad_override = range("battery", [0, 30]);
        bad_override["overrides"] = json!({"NO_BATTERY":31});
        let mut unordered = ramp("ram", ["#000000", "#cccccc"]);
        unordered["map"]["stops"][1]["at"] = json!(0);
        for (path, cable) in [
            (SPIN, wrong_bounds),
            (SPIN, bad_override),
            (SPIN, range("cpu", [0, 31])),
            ("output.file.path", threshold(json!("x"))),
            ("res", range("cpu", [0, 1])),
            ("icon", threshold(json!("ship"))),
            ("overlay.matrix", threshold(json!(true))),
            (SPIN, threshold(json!(true))),
            ("background.summit.snow", threshold(json!("NOPE"))),
            ("icon.punk.chatter", threshold(json!("yes"))),
            ("zine.spot", unordered),
            ("zine.spot", ramp("cpu", ["#000000ff", "#ffffff"])),
        ] {
            let p = project(json!({}), json!({(path):cable}));
            assert!(
                resolve(&p, &Samples::default()).unwrap_err().contains(path),
                "{path}"
            );
        }
        let p = project(
            json!({}),
            json!({"background.trihex.motion":threshold(json!("CLOSEOPEN"))}),
        );
        assert!(
            resolve(
                &p,
                &Samples {
                    cpu: Some(10.),
                    ..Default::default()
                }
            )
            .unwrap_err()
            .contains("CLOSEOPEN")
        );
    }

    #[test]
    fn overlay_angle_keeps_fraction_and_ramp_interpolates_alpha() {
        let mut ramp = ramp("download", ["#ffffffff", "#00000000"]);
        ramp["bounds"] = json!([0, 8]);
        ramp["map"]["stops"]
            .as_array_mut()
            .unwrap()
            .insert(1, json!({"at":0.5,"value":"#ff000080"}));
        let mut angle = range("upload", [0, 90]);
        angle["bounds"] = json!([0, 8]);
        let p = project(
            json!({"overlay":{"matrix":{}}}),
            json!({"overlay.matrix.angle":angle,"overlay.matrix.color":ramp}),
        );
        let r = resolve(
            &p,
            &Samples {
                upload: Some(1.),
                download: Some(6.),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            r.scene["overlay"]["matrix"],
            json!({"angle":11.25,"color":"#80000040"})
        );
    }

    #[test]
    fn a_valid_proto_json_design_can_spell_its_fixed_leaf_in_camel_case() {
        let p = project(
            json!({"icon":{"punk":{"rider":{"spinRpm":7}}}}),
            json!({(SPIN):range("gpu",[2,24])}),
        );
        let r = resolve(&p, &Samples::default()).unwrap();
        assert_eq!(r.cables[SPIN].reason, Some(Fallback::Unavailable));
        assert_eq!(r.scene, p.design);
        let r = resolve(
            &p,
            &Samples {
                gpu: Some(0.),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(r.cables[SPIN].mapped, Some(json!(2)));
        assert_eq!(
            r.scene["icon"]["punk"]["rider"].as_object().unwrap().len(),
            1
        );
    }
}
