//! Private browser drafts and explicit import of legacy v1 projects.
use crate::bindings::{self, Project};
use crate::cfg::{self, Form};
use crate::mapping::{Cable, Samples};
use crate::schema::{FIELDS, Field};
use serde::Deserialize;
use std::collections::BTreeMap;

pub const MAX_BYTES: usize = 1 << 20;

pub fn cables(form: &Form) -> Result<BTreeMap<String, Cable>, String> {
    serde_json::from_str(cfg::get(form, "cables").unwrap_or("{}"))
        .map_err(|e| format!("Cables: {e}"))
}

pub fn from_form(form: &Form) -> Result<Project, String> {
    with_cables(form, cables(form)?)
}

pub fn with_cables(form: &Form, cables: BTreeMap<String, Cable>) -> Result<Project, String> {
    let (w, h) = crate::resolve(form)?;
    Ok(Project {
        version: 1,
        design: cfg::build(form)?,
        size: [w, h],
        cables,
    })
}

pub fn draft(form: &Form) -> Result<String, String> {
    let p = from_form(form)?;
    bindings::resolve(&p, &Samples::default())?;
    let json = serde_json::to_string(&p).map_err(|e| e.to_string())?;
    if json.len() > MAX_BYTES {
        return Err("draft exceeds 1 MiB".into());
    }
    Ok(json)
}

pub fn open(text: &str) -> Result<Form, String> {
    if text.len() > MAX_BYTES {
        return Err("draft exceeds 1 MiB".into());
    }
    let p: Project = serde_json::from_str(text).map_err(|e| e.to_string())?;
    bindings::resolve(&p, &Samples::default())?;
    editor_form(&p).map_err(|e| e.to_string())
}

fn editor_form(p: &Project) -> serde_json::Result<Form> {
    // Let the generator decode protobuf JSON (numeric enums, quoted numbers,
    // field aliases). Its serializer gives the form one spelling per value.
    let design = serde_json::to_value(wallpaper_studio_svg::params::Parameters::deserialize(
        &p.design,
    )?)?;
    let mut form = Form::new();
    for field in FIELDS {
        let path = field.path();
        let node = cfg::at_path(&design, path);
        // Proto3 omits default scalars when serialized. Keep an explicitly
        // supplied zero/default distinct from an absent control where valid.
        let supplied = || cfg::at_path(&p.design, path).is_some_and(|v| !v.is_null());
        let value = match field {
            Field::Choice { branches, .. } => node
                .and_then(|v| branches.iter().find(|b| v[**b].is_object()))
                .map(|b| (*b).to_owned()),
            Field::Toggle { .. } => node.filter(|v| v.is_object()).map(|_| "on".into()),
            Field::Flag { .. } => node
                .filter(|v| v.as_bool() == Some(true))
                .map(|_| "on".into()),
            Field::Color { follow, def, .. } => {
                let color = node
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|v| !v.is_empty());
                if color.is_none() && *follow {
                    form.push((cfg::follow_key(path), "on".into()));
                }
                if def.len() == 9
                    && let Some(suffix) = color.and_then(|v| v.get(7..))
                {
                    form.push((format!("{path}.alpha"), suffix.into()));
                }
                color.map(|v| v.chars().take(7).collect())
            }
            Field::Enum { def, .. } => node
                .and_then(|v| v.as_str())
                .or_else(|| supplied().then_some(*def))
                .map(str::to_owned),
            // BPM zero means generator default and is outside the input range:
            // leave it blank. Optional spin zero survives protobuf serialization.
            Field::Number { min, .. } => node
                .and_then(|v| v.as_f64())
                .map(|n| n.to_string())
                .or_else(|| (*min == 0 && supplied()).then(|| "0".into())),
        };
        if let Some(value) = value {
            form.push((path.into(), value));
        }
    }
    // Blank numeric controls omit the key. Don't fill one with a fixed value
    // on reopening; unseen branches can still start with their UI defaults.
    for field in FIELDS {
        if matches!(field, Field::Number { .. })
            && cfg::get(&form, field.path()).is_none()
            && cfg::visible(field, &form)
        {
            form.push((field.path().into(), String::new()));
        }
    }
    let [w, h] = p.size;
    if let Some((name, _)) = wallpaper_studio_svg::params::RESOLUTIONS
        .iter()
        .find(|(_, size)| *size == (w, h))
    {
        form.push(("res".into(), (*name).into()));
    } else {
        form.push(("res-custom".into(), format!("{w}x{h}")));
    }
    form.push((
        "cables".into(),
        serde_json::to_string(&p.cables).expect("validated cables"),
    ));
    Ok(form)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integral_input_accepts_exponents_but_never_rounds_or_clamps() {
        let spin = "icon.punk.rider.spin_rpm";
        let form = |rpm| cfg::parse(&format!("icon=punk&{spin}={rpm}"));
        let saved = from_form(&form("1e1")).unwrap();
        assert_eq!(
            cfg::at_path(&saved.design, spin).unwrap().as_u64(),
            Some(10)
        );
        assert_eq!(cfg::get(&editor_form(&saved).unwrap(), spin), Some("10"));
        for raw in ["10.0", "100e-1", "0.1e2"] {
            assert_eq!(from_form(&form(raw)).unwrap().design, saved.design);
        }
        for bad in [
            "-1",
            "3.5",
            "3.0000000000000001",
            "1e-999",
            "3.1e1",
            "not-a-number",
        ] {
            assert!(draft(&form(bad)).is_err(), "{bad}");
            assert!(crate::render(&form(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn resaving_keeps_the_camel_case_design_speed_with_an_unavailable_source() {
        let spin = "icon.punk.rider.spin_rpm";
        let original: Project = serde_json::from_value(serde_json::json!({
            "version": 1, "size": [800,600], "design": {"icon":{"punk":{"rider":{"spinRpm":7}}}},
            "cables": { (spin): {"source":"gpu", "map":{"kind":"range","out":[2,24]}} }
        }))
        .unwrap();
        let form = open(&serde_json::to_string(&original).unwrap()).unwrap();
        assert_eq!(cfg::get(&form, spin), Some("7"));
        let resolved = bindings::resolve(&from_form(&form).unwrap(), &Samples::default()).unwrap();
        assert_eq!(
            resolved.cables[spin].reason,
            Some(bindings::Fallback::Unavailable)
        );
        assert_eq!(resolved.scene["icon"]["punk"]["rider"]["spin_rpm"], 7);
    }

    #[test]
    fn reopens_matrix_angle_and_color_without_changing_the_render() {
        let mut p = from_form(&cfg::parse("overlay.matrix=on")).unwrap();
        for color in ["#80000040", "#800000"] {
            p.design["overlay"]["matrix"] = serde_json::json!({"angle":11.25, "color":color});
            let form = editor_form(&p).unwrap();
            let matrix = &cfg::build(&form).unwrap()["overlay"]["matrix"];
            assert_eq!(matrix["color"], color);
            assert_eq!(matrix["angle"], 11.25);
            assert_eq!(
                crate::render(&form).unwrap(),
                wallpaper_studio_svg::render_to_string(&p.design.to_string(), p.size[0], p.size[1])
                    .unwrap()
            );
            assert_eq!(from_form(&form).unwrap().design, p.design);
        }
    }

    #[test]
    fn reopens_decoded_enums_and_numbers_including_default_bpm() {
        let mut p = from_form(&cfg::parse("icon=punk")).unwrap();
        for (rpm, display) in [("7", "7"), ("0", "0")] {
            p.design = serde_json::json!({"background":{"trihex":{"motion":1,"image":0}},
                "seed":"0", "icon":{"punk":{"rider":{"spinRpm":rpm,"bpm":0}}}});
            let form = editor_form(&p).unwrap();
            assert_eq!(cfg::get(&form, "background.trihex.motion"), Some("SCAN"));
            assert_eq!(cfg::get(&form, "icon.punk.rider.spin_rpm"), Some(display));
            assert_eq!(cfg::get(&form, "icon.punk.rider.bpm"), Some(""));
            assert_eq!(cfg::get(&form, "background.trihex.image"), Some("NONE"));
            assert_eq!(cfg::get(&form, "seed"), Some("0"));
            let reopened = from_form(&form).unwrap();
            assert!(cfg::at_path(&reopened.design, "icon.punk.rider.bpm").is_none());
            let render = |p: &Project| {
                wallpaper_studio_svg::render_to_string(&p.design.to_string(), 640, 360).unwrap()
            };
            assert_eq!(render(&p), render(&reopened));
        }
    }

    #[test]
    fn browser_drafts_validate_on_import_and_omit_sessions_and_simulation() {
        let form = cfg::parse(
            r##"icon=park&icon.park.pompom=on&icon.park.beanie.follow=on&icon.park.rider.spin_rpm=&background=summit&background.summit.snow=NO_SNOW&res-custom=640x480&token=secret&sim-cpu=50&cables={"icon.park.rider.spin_rpm":{"source":"cpu","map":{"kind":"range","out":[6,12]}}}"##,
        );
        let mut p = from_form(&form).unwrap();
        let good = draft(&form).unwrap();
        assert!(!good.contains("sim") && !good.contains("secret"));
        let restored = open(&good).unwrap();
        assert_eq!(cfg::get(&restored, "icon"), Some("park"));
        assert_eq!(cfg::get(&restored, "icon.park.rider.spin_rpm"), Some(""));
        assert!(cfg::get(&restored, "icon.park.beanie.follow").is_some());
        assert_eq!(
            serde_json::to_value(from_form(&restored).unwrap()).unwrap(),
            serde_json::to_value(&p).unwrap()
        );
        let rejected = |p: &Project| assert!(open(&serde_json::to_string(p).unwrap()).is_err());
        p.version = 2;
        rejected(&p);
        p.version = 1;
        p.size[0] = 0;
        rejected(&p);
        p.size[0] = 640;
        p.cables
            .insert("output".into(), p.cables.values().next().unwrap().clone());
        rejected(&p);
        p.cables.clear();
        p.design = serde_json::json!({"bogus": 1});
        rejected(&p);
        assert!(open(&format!("{good}{}", " ".repeat(MAX_BYTES))).is_err());
    }
}
