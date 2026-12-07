use serde_json::json;
use std::fs;
use wallpaper_studio_ui::{Frames, Samples, load_project};

#[test]
fn a_running_project_uses_live_readings_not_later_saves() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("active.json");
    let mut project = json!({"version":1,"design":{"icon":{"punk":{"rider":{"spin_rpm":9}}}},"size":[640,360],"cables":{"icon.punk.rider.spin_rpm":{"source":"cpu","map":{"kind":"range","out":[6,12]}}}});
    fs::write(&path, project.to_string()).unwrap();
    let mut frames = Frames::new(load_project(&path).unwrap());
    assert!(frames.is_reactive());
    let cpu = |pct| Samples {
        cpu: pct,
        ..Samples::default()
    };
    let design = frames.step(&cpu(None)).unwrap().unwrap();
    let slow = frames.step(&cpu(Some(0.))).unwrap().unwrap();
    assert_ne!(slow, design);
    assert!(frames.step(&cpu(Some(1.))).unwrap().is_none());
    project["cables"] = json!({});
    project["design"] = json!({"icon":{"ship":{}}});
    let next = tmp.path().join("next");
    fs::write(&next, project.to_string()).unwrap();
    fs::rename(next, &path).unwrap();
    let fast = frames.step(&cpu(Some(100.))).unwrap().unwrap();
    assert_ne!(fast, slow);
    assert_eq!(frames.step(&cpu(None)).unwrap().unwrap(), design);
    let mut fresh = Frames::new(load_project(&path).unwrap());
    assert!(!fresh.is_reactive());
    assert_ne!(fresh.step(&cpu(None)).unwrap().unwrap(), design);
}

#[test]
fn invalid_projects_fail_before_a_first_frame() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("active.json");
    assert!(load_project(&path).is_err());
    fs::write(&path, vec![b' '; 1024 * 1024 + 1]).unwrap();
    assert!(
        load_project(&path)
            .unwrap_err()
            .to_string()
            .contains("1 MiB")
    );
    for (version, cables) in [
        (2, json!({})),
        (
            1,
            json!({"missing":{"source":"cpu","map":{"kind":"range","out":[1,2]}}}),
        ),
    ] {
        fs::write(
            &path,
            json!({"version":version,"cables":cables,"size":[640,360],"design":{}}).to_string(),
        )
        .unwrap();
        assert!(
            Frames::new(load_project(&path).unwrap())
                .step(&Samples::default())
                .is_err()
        );
    }
}
