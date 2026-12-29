//! Compile visual signals into the SVG and their source mappings into sibling JSON.
use crate::bindings::{self, Fallback, Project};
use crate::path;
use crate::schema::{FIELDS, Field};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fmt::Write;
use wallpaper_bind::{Cable, Mapping, Samples};
use wallpaper_studio_svg::params::Glyph;

const MAX_BYTES: usize = 16 << 20;
// Each structural combination needs a separate drawing, including Design.
const MAX_DRAWINGS: usize = 16;
const TOO_MANY: &str = "More than 16 drawings: narrow the seed range or disconnect a switch";

pub fn render(p: &Project, id: &str) -> Result<(String, String), String> {
    let checked = bindings::resolve(p, &Samples::default())?;
    if p.cables.is_empty() {
        return Err("Connect a Patch Bay route or export the Design SVG".into());
    }
    let mut defs = BTreeMap::new();
    let mut mappings = BTreeMap::new();
    let mut drawings = vec![(p.design.clone(), String::from("1"))];
    for (i, (key, cable)) in p.cables.iter().enumerate() {
        match checked.cables[key].reason {
            Some(Fallback::Inactive) => {
                return Err(format!(
                    "{key}: inactive branch; reselect the target in Design before exporting or disconnecting it"
                ));
            }
            Some(Fallback::NoEffect) => {
                return Err(format!(
                    "{key}: this route has no effect. Enable a feature that uses it in Design or through a Patch Bay mapping"
                ));
            }
            _ => {}
        }
        let signal = match key.as_str() {
            "zine.spot" => "spot",
            "icon.park.beanie" => "beanie",
            "overlay.matrix.color" => "rain",
            "overlay.matrix.angle" => "angle",
            "seed" => "seed",
            k if k.ends_with(".spin_rpm") => "rpm",
            k if k.ends_with(".bpm") => "bpm",
            _ => &format!("switch_{i}"),
        };
        let values = choices(&p.design, key, cable)?;
        let mut wire = cable.clone();
        let def = declaration(key, &mut wire, &values)?;
        if defs.insert(signal.to_owned(), def).is_some() {
            return Err(format!("Duplicate signal: {signal}"));
        }
        mappings.insert(signal.to_owned(), wire);
        if values.is_empty() {
            continue;
        }
        if drawings.len() * values.len() > MAX_DRAWINGS {
            return Err(TOO_MANY.into());
        }
        let mut next = vec![];
        for (design, opacity) in drawings {
            for (index, value) in values.iter().enumerate() {
                let mut variant = design.clone();
                path::set(&mut variant, key, value.clone());
                let (selected, fallback) = if key == "seed" {
                    (value.to_string(), values[0].to_string())
                } else {
                    (index.to_string(), "0".into())
                };
                let test =
                    format!("max(0, 1 - abs(round(var(--{signal},{fallback}), 1) - {selected}))");
                next.push((variant, format!("{opacity} * {test}")));
            }
        }
        drawings = next;
    }
    let schema = json_text(json!({
        "$schema":"https://json-schema.org/draft/2020-12/schema",
        "$id":format!("urn:wallpaper:{id}:signals:1"), "$defs":defs
    }))?;
    let mapping = json_text(json!({"version":1,"mappings":mappings}))?;
    let escaped = schema
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let metadata = format!(
        r#"<metadata><signals xmlns="urn:wallpaper-play:signals:3"><schema>{escaped}</schema></signals></metadata>"#
    );
    let mut out = String::new();
    let multiple = drawings.len() > 1;
    for (i, (design, opacity)) in drawings.into_iter().enumerate() {
        let svg = drawing(p, &design)?;
        let (root, content) = svg.split_once('>').ok_or("Missing SVG root")?;
        let body = content
            .trim_end()
            .strip_suffix("</svg>")
            .ok_or("Incomplete SVG")?;
        if multiple {
            let (drawing_label, body) = body
                .strip_prefix("<title>")
                .and_then(|s| s.split_once("</title>"))
                .ok_or("Missing SVG title")?;
            if i == 0 {
                let root = root
                    .strip_suffix(&format!(r#" aria-label="{drawing_label}""#))
                    .ok_or("Missing SVG label")?;
                let label = "Reactive wallpaper";
                write!(
                    out,
                    r#"{root} aria-label="{label}"><title>{label}</title>{metadata}"#
                )
                .unwrap();
            }
            // SVG fragments share an ID and stylesheet namespace. A class such as
            // .zeye exists even in drawings where its animation is switched off.
            let scoped = body
                .replace(" id=\"", &format!(" id=\"v{i}-"))
                .replace("url(#", &format!("url(#v{i}-"))
                .replace("<style>", &format!("<style>@scope (#v{i}){{"))
                .replace("</style>", "}</style>");
            write!(
                out,
                r#"<g id="v{i}" style="opacity:calc({opacity})">{scoped}</g>"#
            )
            .unwrap();
        } else {
            write!(out, "{root}>{metadata}{body}").unwrap();
        }
        if out.len() + 7 > MAX_BYTES {
            return Err("Reactive SVG exceeds 16 MiB; simplify the scene".into());
        }
    }
    out.push_str("</svg>\n");
    parse(&out)?;
    Ok((out, mapping))
}

fn json_text(value: Value) -> Result<String, String> {
    let text = value.to_string();
    if text.len() > 1 << 20 {
        return Err("Reactive schema or mapping exceeds 1 MiB".into());
    }
    Ok(text)
}

fn parse(svg: &str) -> Result<roxmltree::Document<'_>, String> {
    let doc = roxmltree::Document::parse_with_options(
        svg,
        roxmltree::ParsingOptions {
            nodes_limit: 250_000,
            ..Default::default()
        },
    )
    .map_err(|e| format!("Reactive SVG: {e}"))?;
    if doc
        .descendants()
        .any(|n| n.is_element() && n.ancestors().nth(257).is_some())
    {
        return Err("SVG nesting exceeds 256 elements".into());
    }
    Ok(doc)
}

/// The first drawing is always the unavailable-source fallback. Switches use
/// numeric indices, not enum names; the seed range keeps its original units.
fn choices(design: &Value, key: &str, cable: &Cable) -> Result<Vec<Value>, String> {
    let mut values = vec![];
    match &cable.map {
        Mapping::Threshold { stops } => {
            let default = match FIELDS.iter().find(|f| f.path() == key) {
                Some(Field::Flag { .. }) => json!(false),
                Some(Field::Enum { def, .. }) => json!(def),
                _ => return Err(format!("{key}: not a switch")),
            };
            values.push(path::at_path(design, key).cloned().unwrap_or(default));
            for stop in stops {
                if !values.contains(&stop.value) {
                    values.push(stop.value.clone());
                }
            }
        }
        Mapping::Range { out: [a, b] } if key == "seed" => {
            let low = a.min(*b).round() as u32;
            let high = a.max(*b).round() as u32;
            if high - low >= MAX_DRAWINGS as u32 {
                return Err(TOO_MANY.into());
            }
            values.push(design.get("seed").cloned().unwrap_or(json!(0)));
            for seed in low..=high {
                if values[0] != seed {
                    values.push(json!(seed));
                }
            }
        }
        _ => return Ok(values),
    }
    for value in cable.overrides.values() {
        if !values.contains(value) {
            values.push(value.clone());
        }
    }
    if key == "seed"
        && values
            .iter()
            .any(|v| v.as_u64().is_none_or(|n| n > 16_777_215))
    {
        return Err("Use seed values below 16777216 for exact CSS switches".into());
    }
    Ok(values)
}

fn declaration(key: &str, wire: &mut Cable, values: &[Value]) -> Result<Value, String> {
    Ok(match &mut wire.map {
        Mapping::ColorRamp { .. } => json!({"x-kind":"data", "type":"string", "format":"color"}),
        Mapping::Threshold { stops } => {
            for value in stops
                .iter_mut()
                .map(|s| &mut s.value)
                .chain(wire.overrides.values_mut())
            {
                let index = values
                    .iter()
                    .position(|v| v == value)
                    .ok_or("Missing drawing")?;
                *value = json!(index);
            }
            json!({"x-kind":"data", "type":"integer", "enum":(0..values.len()).collect::<Vec<_>>()})
        }
        Mapping::Range { .. } if key == "seed" => {
            // CSS rounds to the nearest drawing, with ties going up. Do not admit gaps.
            let intervals: Vec<_> = values
                .iter()
                .map(|value| {
                    let n = value.as_f64().expect("validated seed");
                    json!({"minimum":(n - 0.5).max(0.), "exclusiveMaximum":n + 0.5})
                })
                .collect();
            json!({"x-kind":"data", "type":"number", "anyOf":intervals})
        }
        Mapping::Range { .. } => {
            let Some(Field::Number { min, max, .. }) = FIELDS.iter().find(|f| f.path() == key)
            else {
                return Err(format!("{key}: not a number"));
            };
            json!({"x-kind":"data", "type":"number", "minimum":min, "maximum":max})
        }
    })
}

fn drawing(p: &Project, design: &Value) -> Result<String, String> {
    let [w, h] = p.size;
    let (_, mut scene) = wallpaper_studio_svg::load(&design.to_string())
        .map_err(|e| format!("Invalid reactive combination: {e}"))?;
    let has = |key: &str| p.cables.contains_key(key);
    if has("zine.spot") {
        scene.spot = format!("var(--spot,{})", scene.spot);
    }
    if let Glyph::Park(park) = &mut scene.glyph
        && has("icon.park.beanie")
    {
        park.beanie = Some(format!(
            "var(--beanie,{})",
            park.beanie.as_ref().unwrap_or(&scene.spot)
        ));
    }
    let rider = format!("icon.{}.rider", scene.glyph.name());
    let spin = has(&format!("{rider}.spin_rpm"));
    let beat = has(&format!("{rider}.bpm"));
    let rig = scene.glyph.rig().copied();
    if spin {
        // Force the generator to include the spinning groups even at Design 0.
        match &mut scene.glyph {
            Glyph::Punk(p) => p.rig.rpm = 1,
            Glyph::Park(p) => p.rig.rpm = 1,
            Glyph::Local(p) => p.rig.rpm = 1,
            _ => return Err("Spin requires a rider".into()),
        }
    }
    let mut css = String::new();
    if let Some(rain) = &mut scene.overlay
        && has("overlay.matrix.color")
    {
        write!(css, ".matrix{{fill:var(--rain,{})}}", rain.color.trim()).unwrap();
        // Alpha now travels with the ink, not with the per-glyph light curve.
        rain.color = "#ffffff".into();
    }
    let mut svg = wallpaper_studio_svg::svg::build_svg(w, h, &scene);
    if let Some(rig) = rig {
        if spin {
            // The forced RPM must not claim motion in the aria-label or title.
            svg = svg.replacen(" spinning ", " ", 2);
            // Zero RPM must give a zero-duration animation, not an infinite one.
            let rpm = format!("round(var(--rpm,{}), 1)", rig.rpm);
            svg = svg.replace(
                "class=\"zspin\" style=\"animation-duration:60s",
                &format!(r#"class="zspin" style="--speed:{rpm};animation-duration:calc(60s * min(1, var(--speed)) / max(1, var(--speed)))"#),
            );
            if !svg.contains("var(--rpm,") {
                return Err("Cannot locate spinning gear in this SVG".into());
            }
        }
        if beat {
            let old = format!(
                "--beat:{}ms",
                wallpaper_studio_svg::geom::fmt(60000. / rig.bpm as f64)
            );
            svg = svg.replace(
                &old,
                &format!("--beat:calc(60000ms / round(var(--bpm,{}), 1))", rig.bpm),
            );
        }
    }
    if let Some(rain) = &scene.overlay
        && has("overlay.matrix.angle")
    {
        // At rest use the exact Design drawing. Live rotation needs enough
        // rain to cover the diagonal at every angle, with glyphs kept upright.
        let diagonal = (w as f64).hypot(h as f64).ceil() as u32;
        if diagonal > 8 * w.min(h) {
            return Err("Reactive Matrix angle requires an aspect ratio narrower than 8:1".into());
        }
        let lat = wallpaper_studio_svg::geom::Lattice::new(w, h);
        let moving = wallpaper_studio_svg::blueprint::matrix::pat_matrix(
            diagonal,
            diagonal,
            &lat,
            scene.seed,
            0.,
            &rain.color,
        );
        let range = parse(&svg)?
            .descendants()
            .find(|n| n.attribute("class") == Some("matrix"))
            .ok_or("Missing Matrix layer")?
            .range();
        let layers = format!(
            r#"<g style="opacity:clamp(0, 0 - var(--angle,-1), 1)">{}</g><g class="live-rain">{moving}</g>"#,
            &svg[range.clone()]
        );
        svg.replace_range(range, &layers);
        css.push_str(".live-rain{opacity:clamp(0, 1 + var(--angle,-1), 1);transform-origin:center;transform:rotate(calc(var(--angle,0)*1deg))}.live-rain text{transform-box:fill-box;transform-origin:center;transform:rotate(calc(var(--angle,0)*-1deg))}");
    }
    Ok(svg.replacen("</style>", &format!("{css}</style>"), 1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{cfg, project};
    use wallpaper_bind::Output;

    #[test]
    fn export_distinguishes_an_ineffective_route_from_an_inactive_branch() {
        let cable = r#"cables={"icon.punk.rider.bpm":{"source":"cpu","map":{"kind":"range","out":[80,120]}}}"#;
        for (icon, reason) in [("punk", "no effect"), ("ship", "inactive")] {
            let draft = project::from_form(&cfg::parse(&format!("icon={icon}&{cable}"))).unwrap();
            let error = render(&draft, "studio_test").unwrap_err();
            assert!(
                error.contains("icon.punk.rider.bpm") && error.contains(reason),
                "{error}"
            );
        }
    }

    fn schema(svg: &str) -> Value {
        let doc = parse(svg).unwrap();
        let block = doc
            .descendants()
            .find(|n| n.has_tag_name(("urn:wallpaper-play:signals:3", "schema")))
            .unwrap();
        serde_json::from_str(block.text().unwrap()).unwrap()
    }

    #[test]
    fn sources_do_not_change_the_drawing() {
        let body = r#"icon=punk&cables={"icon.punk.rider.spin_rpm":{"source":"cpu","map":{"kind":"range","out":[2,24]}}}"#;
        let compile =
            |s: &str| render(&project::from_form(&cfg::parse(s)).unwrap(), "studio_test").unwrap();
        let (svg, mapping) = compile(body);
        let (other, second) = compile(&body.replace("cpu", "battery"));
        assert_eq!(svg, other);
        assert_ne!(mapping, second);
        assert!(svg.contains("var(--rpm,"));
        assert!(!svg.contains("source=") && !svg.contains("bindings:") && !svg.contains("cpu"));
        assert_eq!(
            schema(&svg),
            json!({
                "$schema":"https://json-schema.org/draft/2020-12/schema",
                "$id":"urn:wallpaper:studio_test:signals:1",
                "$defs":{"rpm":{"type":"number", "minimum":0, "maximum":30, "x-kind":"data"}}
            })
        );
        let json: Value = serde_json::from_str(&mapping).unwrap();
        assert_eq!(json["mappings"]["rpm"]["source"], "cpu");
    }

    #[test]
    fn park_and_matrix_signals_match_their_css_properties() {
        let form = r##"icon=park&icon.park.pompom=on&overlay.matrix=on&res-custom=320x240&cables={
            "icon.park.beanie":{"source":"ram","map":{"kind":"color_ramp","stops":[{"at":0,"value":"#000000"},{"at":1,"value":"#ffffff"}]}},
            "icon.park.rider.bpm":{"source":"cpu","map":{"kind":"range","out":[80,120]}},
            "overlay.matrix.color":{"source":"battery","map":{"kind":"color_ramp","stops":[{"at":0,"value":"#000000"},{"at":1,"value":"#ffffff"}]}},
            "overlay.matrix.angle":{"source":"temperature","bounds":[40,85],"map":{"kind":"range","out":[0,90]}}
        }"##;
        let draft = project::from_form(&cfg::parse(form)).unwrap();
        let (svg, mapping) = render(&draft, "studio_test").unwrap();
        let defs = &schema(&svg)["$defs"];
        let json: Value = serde_json::from_str(&mapping).unwrap();
        for name in ["beanie", "bpm", "rain", "angle"] {
            assert!(svg.contains(&format!("var(--{name},")), "{name}");
            assert_eq!(defs[name]["x-kind"], "data");
            assert!(json["mappings"][name].is_object());
        }
        assert_eq!(defs["bpm"]["minimum"], 40);
        assert_eq!(defs["angle"]["maximum"], 360);
    }

    #[test]
    fn fractional_stops_round_trip_at_the_preview_boundary() {
        let form = r##"icon=punk&overlay.matrix=on&res-custom=320x240&cables={"icon.punk.chatter":{"source":"temperature","bounds":[0,125],"map":{"kind":"threshold","stops":[{"at":0,"value":false},{"at":0.776,"value":true}]}},"overlay.matrix.color":{"source":"temperature","bounds":[0,125],"map":{"kind":"color_ramp","stops":[{"at":0.7759999999999999,"value":"#00000000"},{"at":0.776,"value":"#ffffff"}]}}}"##;
        let draft = project::from_form(&cfg::parse(form)).unwrap();
        let samples = Samples {
            temperature: Some(97.),
            ..Default::default()
        };
        let preview = bindings::resolve(&draft, &samples).unwrap();
        assert_eq!(preview.scene["icon"]["punk"]["chatter"], true);
        // At the last stop Play uses the literal RGB, not an interpolated RGBA.
        assert_eq!(preview.scene["overlay"]["matrix"]["color"], "#ffffff");
        let (svg, mapping) = render(&draft, "studio_test").unwrap();
        let defs = &schema(&svg)["$defs"];
        assert_eq!(
            defs["switch_0"],
            json!({"x-kind":"data","type":"integer","enum":[0,1]})
        );
        assert_eq!(
            defs["rain"],
            json!({"x-kind":"data","type":"string","format":"color"})
        );
        let json: Value = serde_json::from_str(&mapping).unwrap();
        let maps = &json["mappings"];
        let ramp = &maps["rain"]["map"]["stops"];
        assert_eq!(ramp[0]["at"], 0.7759999999999999);
        assert_eq!(ramp[1]["at"], 0.776);
        assert_eq!(maps["switch_0"]["map"]["stops"][1]["at"], 0.776);
        let resolve = |name: &str| {
            let wire: Cable = serde_json::from_value(maps[name].clone()).unwrap();
            wire.resolve(&samples).unwrap().unwrap()
        };
        assert_eq!(resolve("switch_0"), Output::Number(1.into()));
        assert!(matches!(resolve("rain"), Output::Color(c) if c.as_str() == "#ffffff"));
    }

    #[test]
    fn threshold_just_below_one_survives_export_and_reparse() {
        let form = r#"icon=punk&cables={"icon.punk.chatter":{"source":"cpu","map":{"kind":"threshold","stops":[{"at":0,"value":false},{"at":0.99999999999999984,"value":true},{"at":1,"value":false}]}}}"#;
        let draft = project::from_form(&cfg::parse(form)).unwrap();
        let (_, mapping) = render(&draft, "studio_test").unwrap();
        let json: Value = serde_json::from_str(&mapping).unwrap();
        let stops = &json["mappings"]["switch_0"]["map"]["stops"];
        assert_eq!(stops[1]["at"], 1.0_f64.next_down(), "{mapping}");
        assert_eq!(stops[2]["at"], 1.0);
    }

    #[test]
    fn switch_overrides_use_drawing_indices_but_seeds_keep_their_units() {
        let form = r#"icon=punk&seed=7&cables={"icon.punk.rider.motion":{"source":"battery","map":{"kind":"threshold","stops":[{"at":0,"value":"BOB"}]},"overrides":{"PLUGGED":"SWAY","NO_BATTERY":"STILL"}},"seed":{"source":"battery","map":{"kind":"range","out":[1.25,0]},"overrides":{"PLUGGED":12}}}"#;
        let draft = project::from_form(&cfg::parse(form)).unwrap();
        let (svg, mapping) = render(&draft, "studio_test").unwrap();
        let defs = &schema(&svg)["$defs"];
        assert_eq!(defs["switch_0"]["enum"], json!([0, 1, 2]));
        assert_eq!(
            defs["seed"],
            json!({"type":"number","x-kind":"data","anyOf":[
                {"minimum":6.5,"exclusiveMaximum":7.5}, {"minimum":0.0,"exclusiveMaximum":0.5},
                {"minimum":0.5,"exclusiveMaximum":1.5}, {"minimum":11.5,"exclusiveMaximum":12.5}
            ]})
        );
        assert!(svg.contains("var(--seed,7)"));
        let json: Value = serde_json::from_str(&mapping).unwrap();
        let maps = &json["mappings"];
        assert_eq!(maps["switch_0"]["map"]["stops"][0]["value"], 1);
        assert_eq!(
            maps["switch_0"]["overrides"],
            json!({"PLUGGED":2,"NO_BATTERY":0})
        );
        assert_eq!(maps["seed"]["overrides"]["PLUGGED"], 12);
        assert_eq!(maps["seed"]["map"]["out"], json!([1.25, 0.]));
    }

    #[test]
    fn reactive_json_limit_includes_serialization() {
        assert!(json_text(json!("a".repeat((1 << 20) - 2))).is_ok());
        assert!(json_text(json!("a".repeat((1 << 20) - 1))).is_err());
    }

    #[test]
    fn reactive_svg_depth_limit_counts_elements() {
        let doc = |depth| format!("{}{}", "<g>".repeat(depth), "</g>".repeat(depth));
        assert!(parse(&doc(256)).is_ok());
        assert!(parse(&doc(257)).is_err());
    }

    #[test]
    fn gear_variants_share_one_neutral_root_title_and_label() {
        let draft = project::from_form(&cfg::parse(
            r#"icon=punk&cables={"icon.punk.rider.gear":{"source":"cpu","map":{"kind":"threshold","stops":[{"at":0,"value":"CROSSED_SKIS"}]}}}"#,
        )).unwrap();
        let (svg, _) = render(&draft, "studio_test").unwrap();
        let doc = parse(&svg).unwrap();
        let root = doc.root_element();
        let label = root.attribute("aria-label").unwrap();
        assert_eq!(label, "Reactive wallpaper");
        let mut titles = doc.descendants().filter(|n| n.has_tag_name("title"));
        let title = titles.next().unwrap();
        assert_eq!(title.parent(), Some(root));
        assert_eq!(title.text(), Some(label));
        assert!(titles.next().is_none());
    }

    #[test]
    fn live_rpm_keeps_the_gear_label_neutral_at_design_zero() {
        let draft = project::from_form(&cfg::parse(
            r#"icon=punk&icon.punk.rider.spin_rpm=0&cables={"icon.punk.rider.spin_rpm":{"source":"cpu","map":{"kind":"range","out":[0,24]}}}"#,
        )).unwrap();
        let (svg, _) = render(&draft, "studio_test").unwrap();
        assert!(svg.contains("var(--rpm,0)"));
        let doc = parse(&svg).unwrap();
        let label = doc.root_element().attribute("aria-label").unwrap();
        let title = doc.descendants().find(|n| n.has_tag_name("title")).unwrap();
        assert_eq!(title.text(), Some(label));
        assert!(label.contains("over a snowboard"), "{label}");
    }
}
