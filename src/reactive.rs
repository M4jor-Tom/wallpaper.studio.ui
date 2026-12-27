//! Compile validated editor routes to v1 CSS bindings. No readings or project data.
use crate::bindings::{self, Fallback, Project};
use crate::mapping::{Cable, Mapping, Samples};
use crate::schema::{FIELDS, Field};
use crate::{page, path};
use serde_json::{Value, json};
use std::fmt::Write;
use wallpaper_studio_svg::params::Glyph;

const MAX_BYTES: usize = 16 << 20;
// Each structural combination needs a separate drawing, including Design.
const MAX_DRAWINGS: usize = 16;
const TOO_MANY: &str = "More than 16 drawings: narrow the seed range or disconnect a switch";

pub fn render(p: &Project) -> Result<String, String> {
    let checked = bindings::resolve(p, &Samples::default())?;
    if p.cables.is_empty() {
        return Err("Connect a Patch Bay route or export the Design SVG".into());
    }
    let mut metadata =
        String::from(r#"<metadata><bindings xmlns="urn:wallpaper-play:bindings:1">"#);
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
        let name = match key.as_str() {
            "zine.spot" => "--spot",
            "icon.park.beanie" => "--beanie",
            "overlay.matrix.color" => "--rain",
            "overlay.matrix.angle" => "--angle",
            k if k.ends_with(".spin_rpm") => "--rpm",
            k if k.ends_with(".bpm") => "--bpm",
            _ => &format!("--switch-{i}"),
        };
        let values = choices(&p.design, key, cable)?;
        declaration(&mut metadata, name, cable, &values)?;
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
                    format!("max(0, 1 - abs(round(var({name},{fallback}), 1) - {selected}))");
                next.push((variant, format!("{opacity} * {test}")));
            }
        }
        drawings = next;
    }
    metadata.push_str("</bindings></metadata>");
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
    Ok(out)
}

fn parse(svg: &str) -> Result<roxmltree::Document<'_>, String> {
    roxmltree::Document::parse_with_options(
        svg,
        roxmltree::ParsingOptions {
            nodes_limit: 250_000,
            ..Default::default()
        },
    )
    .map_err(|e| format!("Reactive SVG: {e}"))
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

// Only fixed names, typed numbers, closed enums and validated hex reach XML.
fn declaration(xml: &mut String, name: &str, c: &Cable, values: &[Value]) -> Result<(), String> {
    let tag = match c.map {
        Mapping::Range { .. } => "range",
        Mapping::ColorRamp { .. } => "color",
        Mapping::Threshold { .. } => "threshold",
    };
    let source = page::source_display(c.source).0;
    write!(xml, r#"<{tag} name="{name}" source="{source}""#).unwrap();
    if let Some([low, high]) = c.bounds {
        write!(xml, r#" low="{low}" high="{high}""#).unwrap();
    }
    if let Mapping::Range { out: [min, max] } = c.map {
        write!(xml, r#" min="{min}" max="{max}""#).unwrap();
    }
    xml.push('>');
    let literal = |v: &Value| match c.map {
        Mapping::Threshold { .. } => values.iter().position(|x| x == v).unwrap().to_string(),
        _ => v.as_str().map_or_else(|| v.to_string(), str::to_owned),
    };
    let mut stop = |at: f64, value: &str| {
        let percent = at * 100.;
        // v1 divides by 100. Even one ULP can flip a switch or shift a tight ramp.
        if percent / 100. != at {
            return Err(format!(
                "{name}: {tag} stop {at} cannot be represented exactly as an SVG percentage"
            ));
        }
        write!(xml, r#"<stop at="{percent}" value="{value}"/>"#).unwrap();
        Ok(())
    };
    match &c.map {
        Mapping::Range { .. } => (),
        Mapping::ColorRamp { stops } => {
            for s in stops {
                stop(s.at, &s.value)?;
            }
        }
        Mapping::Threshold { stops } => {
            for s in stops {
                stop(s.at, &literal(&s.value))?;
            }
        }
    }
    for (state, value) in &c.overrides {
        write!(
            xml,
            r#"<override state={} value="{}"/>"#,
            json!(state),
            literal(value)
        )
        .unwrap();
    }
    write!(xml, "</{tag}>").unwrap();
    Ok(())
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

    #[test]
    fn export_distinguishes_an_ineffective_route_from_an_inactive_branch() {
        let cable = r#"cables={"icon.punk.rider.bpm":{"source":"cpu","map":{"kind":"range","out":[80,120]}}}"#;
        for (icon, reason) in [("punk", "no effect"), ("ship", "inactive")] {
            let draft = project::from_form(&cfg::parse(&format!("icon={icon}&{cable}"))).unwrap();
            let error = render(&draft).unwrap_err();
            assert!(
                error.contains("icon.punk.rider.bpm") && error.contains(reason),
                "{error}"
            );
        }
    }

    #[test]
    fn threshold_percentages_must_preserve_the_preview_boundary() {
        let form = r#"icon=punk&cables={"icon.punk.chatter":{"source":"temperature","bounds":[0,125],"map":{"kind":"threshold","stops":[{"at":0,"value":false},{"at":0.776,"value":true}]}}}"#;
        let draft = project::from_form(&cfg::parse(form)).unwrap();
        let samples = Samples {
            temperature: Some(97.),
            ..Default::default()
        };
        let preview = bindings::resolve(&draft, &samples).unwrap();
        assert_eq!(preview.scene["icon"]["punk"]["chatter"], true);
        assert!(render(&draft).is_err_and(|e| e.contains("threshold stop 0.776")));

        let control = project::from_form(&cfg::parse(&form.replace("0.776", "0.8"))).unwrap();
        assert!(
            render(&control)
                .unwrap()
                .contains(r#"<stop at="80" value="1"/>"#)
        );
    }

    #[test]
    fn color_percentages_must_preserve_the_preview_ramp() {
        let form = r##"icon=punk&cables={"zine.spot":{"source":"temperature","bounds":[0,125],"map":{"kind":"color_ramp","stops":[{"at":0.7759999999999999,"value":"#000000"},{"at":0.776,"value":"#ffffff"}]}}}"##;
        let ramp = |end: f64| {
            project::from_form(&cfg::parse(&form.replace("0.776", &end.to_string()))).unwrap()
        };
        let samples = Samples {
            temperature: Some(97.),
            ..Default::default()
        };
        let spot =
            |p: &Project| bindings::resolve(p, &samples).unwrap().scene["zine"]["spot"].clone();
        let draft = ramp(0.776);
        assert_eq!(spot(&draft), "#ffffff");
        assert_eq!(spot(&ramp(0.776 * 100. / 100.)), "#808080");
        assert!(render(&draft).is_err_and(|e| e.contains("color stop 0.776")));
        assert!(
            render(&ramp(0.8))
                .unwrap()
                .contains(r##"<stop at="80" value="#ffffff"/>"##)
        );
    }

    #[test]
    fn gear_variants_share_one_neutral_root_title_and_label() {
        let draft = project::from_form(&cfg::parse(
            r#"icon=punk&cables={"icon.punk.rider.gear":{"source":"cpu","map":{"kind":"threshold","stops":[{"at":0,"value":"CROSSED_SKIS"}]}}}"#,
        )).unwrap();
        let svg = render(&draft).unwrap();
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
        let svg = render(&draft).unwrap();
        assert!(svg.contains("var(--rpm,0)"));
        let doc = parse(&svg).unwrap();
        let label = doc.root_element().attribute("aria-label").unwrap();
        let title = doc.descendants().find(|n| n.has_tag_name("title")).unwrap();
        assert_eq!(title.text(), Some(label));
        assert!(label.contains("over a snowboard"), "{label}");
    }
}
