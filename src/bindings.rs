//! A project stores only Design and cables; readings belong to one resolve call.

use crate::mapping::{Cable, Mapping, Samples, Stop};
use crate::path;
use crate::schema::{self, FIELDS, Field};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use wallpaper_studio_svg::color::{hex_rgb, hex_rgba};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub version: u32,
    pub design: Value,
    pub size: [u32; 2],
    pub cables: BTreeMap<String, Cable>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Fallback {
    Inactive,
    NoEffect,
    Unavailable,
}

#[derive(Debug)]
pub struct CableResult {
    pub mapped: Option<Value>,
    pub reason: Option<Fallback>,
}

#[derive(Debug)]
pub struct Resolved {
    pub scene: Value,
    pub cables: BTreeMap<String, CableResult>,
}

fn validate_color(default: &str, color: &str) -> Result<(), String> {
    if color.trim() != color {
        return Err("expected a hex color without whitespace".into());
    }
    if default.len() == 9 {
        hex_rgba(color).map(drop)
    } else {
        hex_rgb(color).map(drop)
    }
}

fn validate_value(field: &Field, value: &Value) -> Result<(), String> {
    let valid = match field {
        Field::Number { min, max, .. } => value.as_f64().is_some_and(|n| {
            (*min as f64..=*max as f64).contains(&n)
                && (!field.integral() || value.as_i64().is_some())
        }),
        Field::Color { def, .. } => {
            return validate_color(def, value.as_str().ok_or("expected a color")?);
        }
        Field::Enum { values, .. } => value.as_str().is_some_and(|s| values.contains(&s)),
        Field::Flag { .. } => value.is_boolean(),
        _ => false,
    };
    if valid {
        Ok(())
    } else {
        Err(format!("invalid target value: {value}"))
    }
}

fn validate_stops<T>(stops: &[Stop<T>]) -> Result<(), String> {
    if stops.iter().any(|s| !(0.0..=1.0).contains(&s.at))
        || stops.windows(2).any(|pair| pair[0].at >= pair[1].at)
    {
        return Err("stop positions must increase strictly within 0–1".into());
    }
    Ok(())
}

fn validate_target(field: &Field, cable: &Cable) -> Result<(), String> {
    match (&cable.map, field) {
        (Mapping::Range { out }, Field::Number { min, max, .. })
            if out.iter().all(|n| (*min as f64..=*max as f64).contains(n)) => {}
        (Mapping::ColorRamp { stops }, Field::Color { def, .. }) => {
            if stops.len() < 2 {
                return Err("a color ramp needs at least two stops".into());
            }
            validate_stops(stops)?;
            for stop in stops {
                validate_color(def, &stop.value)?;
            }
        }
        (Mapping::Threshold { stops }, Field::Flag { .. } | Field::Enum { .. }) => {
            if stops.first().is_none_or(|s| s.at != 0.) {
                return Err("a threshold must start at zero".into());
            }
            validate_stops(stops)?;
            for stop in stops {
                validate_value(field, &stop.value)?;
            }
        }
        _ => return Err("wrong mapping kind or output range for target".into()),
    }
    for value in cable.overrides.values() {
        validate_value(field, value)?;
    }
    Ok(())
}

/// Missing choices keep their schema defaults. A cable supplies its own
/// temporary color even when Design inherits that color from another field.
fn selectors(design: &Value) -> BTreeMap<&'static str, &'static str> {
    FIELDS
        .iter()
        .filter_map(|field| {
            let path = field.path();
            let node = path::at_path(design, path)?;
            let selected = match field {
                Field::Choice { branches, .. } => {
                    *branches.iter().find(|b| node[**b].is_object())?
                }
                Field::Toggle { .. } if node.is_object() => "on",
                _ => return None,
            };
            Some((path, selected))
        })
        .collect()
}

fn resolve_one(
    field: &Field,
    cable: &Cable,
    samples: &Samples,
    inactive: Option<Fallback>,
) -> Result<CableResult, String> {
    validate_target(field, cable)?;
    let mapped = cable
        .preview(samples, field.integral())?
        .filter(|_| inactive.is_none());
    let reason = inactive.or_else(|| mapped.is_none().then_some(Fallback::Unavailable));
    Ok(CableResult { mapped, reason })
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
    let (params, _) = wallpaper_studio_svg::load(&project.design.to_string())
        .map_err(|e| format!("Design: {e}"))?;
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
        let inactive = if !schema::visible(field, |p| selectors.get(p).copied(), |_| false) {
            Some(Fallback::Inactive)
        } else if !crate::effects::useful(path, &design, &selectors, &project.cables) {
            Some(Fallback::NoEffect)
        } else {
            None
        };
        let result =
            resolve_one(field, cable, samples, inactive).map_err(|e| format!("{path}: {e}"))?;
        if let Some(value) = &result.mapped {
            path::set(&mut scene, path, value.clone());
        }
        cables.insert(path.clone(), result);
    }
    if scene != project.design {
        wallpaper_studio_svg::load(&scene.to_string()).map_err(|e| e.to_string())?;
    }
    Ok(Resolved { scene, cables })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mapping::{BatteryState, Source};
    use serde_json::json;

    const SPIN: &str = "icon.punk.rider.spin_rpm";

    #[test]
    fn form_cables_round_trip_without_extra_fields() {
        let form = json!({
            "source":"battery",
            "map":{"kind":"threshold","stops":[{"at":0.0,"value":true}]},
            "overrides":{"NO_BATTERY":false}
        });
        let cable: Cable = serde_json::from_value(form.clone()).unwrap();
        assert_eq!(serde_json::to_value(cable).unwrap(), form);
        for (path, value) in [
            ("/source", json!("unknown")),
            ("/overrides", json!({"UNKNOWN":true})),
            ("/map/stops/0", json!({"at":0,"value":true,"extra":false})),
        ] {
            let mut bad = form.clone();
            *bad.pointer_mut(path).unwrap() = value;
            assert!(serde_json::from_value::<Cable>(bad).is_err(), "{path}");
        }
    }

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
    #[test]
    fn daylight_uses_the_design_when_unavailable() {
        let p = project(
            json!({"icon":{"punk":{"rider":{"spin_rpm":9}}}}),
            json!({(SPIN):range("daylight", [2,24])}),
        );
        for (daylight, want) in [(None, 9), (Some(0.), 2), (Some(50.), 13)] {
            let s = Samples {
                daylight,
                ..Samples::default()
            };
            let scene = resolve(&p, &s).unwrap().scene;
            assert_eq!(scene["icon"]["punk"]["rider"]["spin_rpm"], want);
        }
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
    fn palette_and_binding_channels_agree() {
        let p = project(
            json!({"overlay":{"matrix":{}}}),
            json!({"overlay.matrix.color":ramp("battery",["#ff0000","#00FF00"])}),
        );
        let s = Samples {
            battery_charge: Some(50.),
            ..Samples::default()
        };
        let r = resolve(&p, &s).unwrap();
        assert_eq!(r.scene["overlay"]["matrix"]["color"], "#808000");
        assert_eq!(
            wallpaper_studio_svg::color::mix("#ff0000", "#00ff00", 0.5),
            "#808000"
        );
    }

    #[test]
    fn interior_color_stops_clamp_and_round_all_channels_to_even() {
        let mut cable = ramp("ram", ["#00000000", "#05050505"]);
        cable["bounds"] = json!([0, 100]);
        cable["map"]["stops"][0]["at"] = json!(0.25);
        cable["map"]["stops"][1]["at"] = json!(0.75);
        let p = project(
            json!({"overlay":{"matrix":{}}}),
            json!({"overlay.matrix.color":cable}),
        );
        for (ram, expected) in [(0., "#00000000"), (50., "#02020202"), (100., "#05050505")] {
            let sample = Samples {
                ram: Some(ram),
                ..Default::default()
            };
            assert_eq!(
                resolve(&p, &sample).unwrap().scene["overlay"]["matrix"]["color"],
                expected
            );
        }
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
            if cpu == 58.0 {
                assert_eq!(
                    p.cables[SPIN].preview(&sample, false).unwrap(),
                    Some(json!(14.5))
                );
            }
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
        assert_eq!(
            resolve(&p, &Samples::default()).unwrap().cables[bpm].reason,
            Some(Fallback::NoEffect)
        );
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
                    path::set(&mut design, field.path(), value.clone());
                    let svg = wallpaper_studio_svg::render_to_string(&design.to_string(), 320, 240)
                        .unwrap();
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
    fn reject_invalid_stop_positions_even_on_inactive_cables() {
        for (path, cable, positions) in [
            (
                "icon.punk.chatter",
                threshold(json!(true)),
                vec![vec![], vec![0.1], vec![0., 0.], vec![0., 1.1]],
            ),
            (
                "zine.spot",
                ramp("cpu", ["#ffffff", "#000000"]),
                vec![vec![0.], vec![-0.1, 1.], vec![0.8, 0.2]],
            ),
        ] {
            for ats in positions {
                let mut cable = cable.clone();
                let value = cable["map"]["stops"][0]["value"].clone();
                cable["map"]["stops"] = ats
                    .iter()
                    .map(|at| json!({"at":at,"value":value}))
                    .collect();
                let p = project(json!({}), json!({(path):cable}));
                assert!(
                    resolve(&p, &Samples::default()).unwrap_err().contains(path),
                    "{ats:?}"
                );
            }
        }
    }

    #[test]
    fn reject_invalid_documents_even_without_a_reading() {
        let mut p = project(json!({"unknown":true}), json!({}));
        assert!(
            resolve(&p, &Samples::default())
                .unwrap_err()
                .starts_with("Design:")
        );
        p.design = json!({});
        for size in [[0, 1], [32769, 32768], [1, 65]] {
            p.size = size;
            assert!(
                resolve(&p, &Samples::default())
                    .unwrap_err()
                    .contains("size")
            );
        }
        p.size = [32768, 512];
        resolve(&p, &Samples::default()).unwrap();
        p.version = 2;
        assert!(resolve(&p, &Samples::default()).is_err());
        let mut wrong_bounds = range("gpu", [0, 30]);
        wrong_bounds["bounds"] = json!([10, 90]);
        let mut non_battery = range("cpu", [0, 30]);
        non_battery["overrides"] = json!({"PLUGGED":10});
        let mut bad_ink = ramp("battery", ["#000000", "#ffffff"]);
        bad_ink["overrides"] = json!({"ON_BATTERY":"#123456 "});
        let mut bad_override = range("battery", [0, 30]);
        bad_override["overrides"] = json!({"NO_BATTERY":31});
        let mut fractional = range("battery", [0, 30]);
        fractional["overrides"] = json!({"PLUGGED":2.5});
        let mut unordered = ramp("ram", ["#000000", "#cccccc"]);
        unordered["map"]["stops"][1]["at"] = json!(0);
        for (path, cable) in [
            (SPIN, wrong_bounds),
            (SPIN, non_battery),
            ("zine.spot", bad_ink),
            (
                "overlay.matrix.color",
                ramp("ram", [" #ff0000 ", "#00FF00"]),
            ),
            (
                "overlay.matrix.color",
                ramp("ram", ["#FFAAFF+0", "#00FF00"]),
            ),
            (SPIN, bad_override),
            (SPIN, fractional),
            (SPIN, range("cpu", [-1, 30])),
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
