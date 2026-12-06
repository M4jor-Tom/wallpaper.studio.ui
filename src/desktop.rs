//! The applied document contains no session, preview or sensor state.
use crate::bindings::{self, Project, Samples};
use crate::cfg::{self, Form};
use crate::schema::{FIELDS, Field};
use serde::Deserialize;
use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const MAX_BYTES: u64 = 1024 * 1024;

pub fn active_path() -> Option<PathBuf> {
    let absolute = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    absolute("XDG_CONFIG_HOME")
        .or_else(|| absolute("HOME").map(|p| p.join(".config")))
        .map(|p| p.join("wallpaper.studio.bind/active.json"))
}

pub fn project(form: &Form) -> Result<Project, String> {
    let (w, h) = crate::resolve(form)?;
    Ok(Project {
        version: 1,
        design: cfg::build(form)?,
        size: [w, h],
        cables: serde_json::from_str(cfg::get(form, "cables").unwrap_or("{}"))
            .map_err(|e| format!("Cables: {e}"))?,
    })
}

pub fn load(path: &Path) -> io::Result<Project> {
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(io::Error::other("applied project exceeds 1 MiB"));
    }
    Ok(serde_json::from_slice(&bytes)?)
}

pub fn save_project(path: &Path, p: &Project) -> Result<(), String> {
    bindings::resolve(p, &Samples::default())?;
    let persist = || -> io::Result<()> {
        let bytes = serde_json::to_vec(p)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(io::Error::other("project exceeds 1 MiB"));
        }
        let dir = path.parent().expect("active document has a directory");
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(&bytes)?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    };
    persist().map_err(|e| format!("{}: {e}", path.display()))
}

pub fn notify_plugin() -> String {
    match Command::new("noctalia")
        .args([
            "msg",
            "plugin",
            "theta/wallpaper.studio.bind:takeover",
            "all",
            "apply",
        ])
        .output()
    {
        Ok(r) if r.status.success() => "Saved; Apply sent to the desktop plugin.".into(),
        Ok(r) => format!(
            "Saved; desktop plugin did not accept Apply ({}): {}",
            r.status,
            String::from_utf8_lossy(&r.stderr).trim()
        ),
        Err(e) => format!("Saved; desktop plugin unavailable: {e}"),
    }
}

pub fn editor_form(p: &Project) -> serde_json::Result<Form> {
    // Let the generator decode protobuf JSON (numeric enums, quoted numbers,
    // field aliases). Its serializer gives the form one spelling per value.
    let design = serde_json::to_value(bgsvg::params::Parameters::deserialize(&p.design)?)?;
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
                if color.is_none() && follow.is_some() {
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
    if let Some((name, _)) = bgsvg::params::RESOLUTIONS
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
    form.extend(
        bgsvg::mood::Mood::ALL
            .iter()
            .map(|m| ("mood".into(), m.as_str().into())),
    );
    Ok(form)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{cfg, route, signals::Sampler};
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use tiny_http::Method;

    #[test]
    fn desktop_integral_input_accepts_exponents_but_never_rounds_or_clamps() {
        let active = tempfile::tempdir().unwrap();
        let path = active.path().join("active.json");
        let spin = "icon.punk.rider.spin_rpm";
        let form = |rpm| cfg::parse(&format!("icon=punk&{spin}={rpm}"));
        let apply = |rpm| save_project(&path, &project(&form(rpm))?);
        apply("1e1").unwrap();
        let saved = load(&path).unwrap();
        assert_eq!(
            cfg::at_path(&saved.design, spin).unwrap().as_u64(),
            Some(10)
        );
        assert_eq!(cfg::get(&editor_form(&saved).unwrap(), spin), Some("10"));
        let good = fs::read(&path).unwrap();
        for raw in ["10.0", "100e-1", "0.1e2"] {
            assert_eq!(project(&form(raw)).unwrap().design, saved.design);
        }
        for bad in [
            "-1",
            "3.5",
            "3.0000000000000001",
            "1e-999",
            "3.1e1",
            "not-a-number",
        ] {
            assert!(apply(bad).is_err(), "{bad}");
            assert!(crate::render(&form(bad)).is_err(), "{bad}");
            assert_eq!(fs::read(&path).unwrap(), good);
        }
    }

    #[test]
    fn desktop_reapply_keeps_the_camel_case_design_speed_with_an_unavailable_source() {
        let dir = tempfile::tempdir().unwrap();
        let active = dir.path().join("active.json");
        let spin = "icon.punk.rider.spin_rpm";
        let original: Project = serde_json::from_value(serde_json::json!({
            "version": 1, "size": [800,600], "design": {"icon":{"punk":{"rider":{"spinRpm":7}}}},
            "cables": { (spin): {"source":"gpu", "map":{"kind":"range","out":[2,24]}} }
        }))
        .unwrap();
        save_project(&active, &original).unwrap();
        let form = editor_form(&load(&active).unwrap()).unwrap();
        assert_eq!(cfg::get(&form, spin), Some("7"));
        save_project(&active, &project(&form).unwrap()).unwrap();
        let resolved = bindings::resolve(&load(&active).unwrap(), &Samples::default()).unwrap();
        assert_eq!(
            resolved.cables[spin].reason,
            Some(bindings::Fallback::Unavailable)
        );
        assert_eq!(resolved.scene["icon"]["punk"]["rider"]["spin_rpm"], 7);
    }

    #[test]
    fn desktop_reopens_matrix_angle_and_color_without_changing_the_render() {
        let mut p = project(&cfg::parse("overlay.matrix=on")).unwrap();
        for color in ["#80000040", "#800000"] {
            p.design["overlay"]["matrix"] = serde_json::json!({"angle":11.25, "color":color});
            let form = editor_form(&p).unwrap();
            let matrix = &cfg::build(&form).unwrap()["overlay"]["matrix"];
            assert_eq!(matrix["color"], color);
            assert_eq!(matrix["angle"], 11.25);
            assert_eq!(
                crate::render(&form).unwrap(),
                bgsvg::render_to_string(&p.design.to_string(), p.size[0], p.size[1]).unwrap()
            );
            assert_eq!(project(&form).unwrap().design, p.design);
        }
    }

    #[test]
    fn desktop_reopens_decoded_enums_and_numbers_including_default_bpm() {
        let mut p = project(&cfg::parse("icon=punk")).unwrap();
        for (rpm, display) in [("7", "7"), ("0", "0")] {
            p.design = serde_json::json!({"background":{"trihex":{"motion":1,"image":0}},
                "seed":"0", "icon":{"punk":{"rider":{"spinRpm":rpm,"bpm":0}}}});
            let form = editor_form(&p).unwrap();
            assert_eq!(cfg::get(&form, "background.trihex.motion"), Some("SCAN"));
            assert_eq!(cfg::get(&form, "icon.punk.rider.spin_rpm"), Some(display));
            assert_eq!(cfg::get(&form, "icon.punk.rider.bpm"), Some(""));
            assert_eq!(cfg::get(&form, "background.trihex.image"), Some("NONE"));
            assert_eq!(cfg::get(&form, "seed"), Some("0"));
            let reapplied = project(&form).unwrap();
            assert!(cfg::at_path(&reapplied.design, "icon.punk.rider.bpm").is_none());
            let render =
                |p: &Project| bgsvg::render_to_string(&p.design.to_string(), 640, 360).unwrap();
            assert_eq!(render(&p), render(&reapplied));
        }
    }

    #[test]
    fn desktop_apply_is_private_atomic_and_simulation_free() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("config");
        let active = root.join("wallpaper.studio.bind/active.json");
        let form = cfg::parse(
            r##"icon=park&icon.park.pompom=on&icon.park.beanie.follow=on&icon.park.rider.spin_rpm=&background=summit&background.summit.snow=NO_SNOW&res-custom=640x480&mode=simulate&sim-cpu=50&cables={"icon.park.rider.spin_rpm":{"source":"cpu","map":{"kind":"range","out":[6,12]}}}"##,
        );
        route(
            &Method::Post,
            "/preview",
            "",
            None,
            &mut Sampler::default(),
            Some(&active),
        );
        assert!(!root.exists());
        let mut p = project(&form).unwrap();
        save_project(&active, &p).unwrap();
        let good = fs::read(&active).unwrap();
        assert!(!String::from_utf8_lossy(&good).contains("sim"));
        assert_eq!(
            fs::metadata(&active).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let restored = editor_form(&load(&active).unwrap()).unwrap();
        assert_eq!(cfg::get(&restored, "icon"), Some("park"));
        assert_eq!(cfg::get(&restored, "icon.park.rider.spin_rpm"), Some(""));
        assert!(cfg::get(&restored, "icon.park.beanie.follow").is_some());
        assert_eq!(
            serde_json::to_value(project(&restored).unwrap()).unwrap(),
            serde_json::to_value(&p).unwrap()
        );
        p.version = 2;
        assert!(save_project(&active, &p).is_err());
        p.version = 1;
        p.size[0] = 0;
        assert!(save_project(&active, &p).is_err());
        p.size[0] = 640;
        p.cables
            .insert("output".into(), p.cables.values().next().unwrap().clone());
        assert!(save_project(&active, &p).is_err());
        p.cables.clear();
        p.design = serde_json::json!({"bogus": 1});
        assert!(save_project(&active, &p).is_err());
        assert_eq!(fs::read(&active).unwrap(), good);
    }
}
