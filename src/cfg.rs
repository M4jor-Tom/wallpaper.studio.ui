//! The posted form *is* the config. There is no model between them: every
//! control's `name` is its dotted path, and this walks FIELDS in order turning
//! those pairs into the JSON the renderer parses.
//!
//! Nothing here removes a key. `cfg.ts` needed `clearPath` because one mutable
//! object outlived every edit; a config built fresh per request only ever has
//! to decline to add.

use crate::schema::{FIELDS, Field, Gate, Item, gates, item, rows_with};
use serde_json::{Value, json};
use std::borrow::Cow;

pub type Form = Vec<(String, String)>;

#[cfg(feature = "editor")]
pub fn parse(body: &str) -> Form {
    form_urlencoded::parse(body.as_bytes())
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect()
}

pub fn get<'a>(form: &'a Form, key: &str) -> Option<&'a str> {
    form.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

/// The form key of a following colour's checkbox. It is no `FIELDS` path, so
/// it can't collide with a control.
pub fn follow_key(path: &str) -> String {
    format!("{path}.follow")
}

/// Whether the reader has this item on.
fn is_on(item: Item, form: &Form) -> bool {
    match item {
        // an absent choice means the default branch, which is what the radio
        // renders checked -- answering "is the branch posted" instead would
        // hide fields under a branch the reader can see selected
        Item::Branch {
            choice,
            branch,
            def,
        } => get(form, choice).unwrap_or(def) == branch,
        Item::Toggle(t) => get(form, t).is_some(),
    }
}

/// Whether one gate lets its field through for this form.
pub fn holds(gate: &Gate, form: &Form) -> bool {
    match gate {
        Gate::Item(i) => is_on(*i, form),
        Gate::Mood { moods, .. } => rows_with(moods).filter_map(item).any(|i| is_on(i, form)),
        Gate::Unfollowed(p) => get(form, &follow_key(p)).is_none(),
    }
}

/// A field is offered only when all its gates hold -- an icon motion means
/// nothing on a ship, a rain angle means nothing with no rain, and a beanie
/// colour means nothing while the beanie follows the spot ink.
///
/// These gates decide what reaches the renderer. The dock applies them too,
/// then shows only the controls belonging to the open tab.
pub fn visible(field: &Field, form: &Form) -> bool {
    gates(field).iter().all(|g| holds(g, form))
}

/// Native RGB pickers can't carry opacity. For RGBA fields keep a separate
/// suffix (including an empty one for opaque RGB); only new drafts default it.
pub fn picker_alpha<'a>(form: Option<&'a Form>, path: &str, def: &'a str) -> Option<&'a str> {
    (def.len() == 9).then(|| {
        form.and_then(|f| get(f, &format!("{path}.alpha")))
            .unwrap_or(&def[7..])
    })
}

fn parse_number(field: &Field, raw: &str) -> Result<serde_json::Number, String> {
    let Field::Number { path, min, max, .. } = field else {
        unreachable!("only number controls use the number parser")
    };
    let n: f64 = raw
        .parse()
        .map_err(|_| format!("{path}: expected a number"))?;
    if !(*min as f64..=*max as f64).contains(&n) {
        return Err(format!("{path}: expected {min}–{max}"));
    }
    if let Ok(integer) = raw.parse::<u64>() {
        return Ok(integer.into());
    }
    if field.integral() {
        // f64 alone would round e.g. 3.0000000000000001 to 3. Check that
        // shifting the decimal point leaves only zeroes to its right.
        let (mantissa, exponent) = raw.split_once(['e', 'E']).unwrap_or((raw, "0"));
        let places = mantissa.split_once('.').map_or(0, |(_, frac)| frac.len());
        let digits = mantissa.trim_start_matches(['+', '-']).replace('.', "");
        let significant = digits.trim_end_matches('0');
        let zeroes = digits.len() - significant.len();
        if !significant.is_empty()
            && !exponent
                .parse::<i64>()
                .is_ok_and(|e| e >= places as i64 - zeroes as i64)
        {
            return Err(format!("{path}: expected a whole number"));
        }
        // Integral fields are bounded to at most u32::MAX, exactly representable.
        return Ok((n as u64).into());
    }
    Ok(serde_json::Number::from_f64(n).expect("bounded finite number"))
}

// Protobuf JSON accepts both the schema name and lowerCamelCase. Use the
// spelling already in the document so reading and patching agree.
fn field_key<'a>(node: &Value, key: &'a str) -> Cow<'a, str> {
    if let Some((head, tail)) = key.split_once('_')
        && node.get(key).is_none()
    {
        let mut alias = head.to_owned();
        for word in tail.split('_') {
            let mut chars = word.chars();
            if let Some(c) = chars.next() {
                alias.push(c.to_ascii_uppercase());
                alias.push_str(chars.as_str());
            }
        }
        if node.get(&alias).is_some() {
            return Cow::Owned(alias);
        }
    }
    Cow::Borrowed(key)
}

pub fn at_path<'a>(cfg: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.')
        .try_fold(cfg, |node, key| node.get(field_key(node, key).as_ref()))
}

/// Set one dotted path, creating the objects on the way and replacing only the
/// leaf. FIELDS is ordered so a branch is created before the fields inside it.
pub(crate) fn set(cfg: &mut Value, path: &str, value: Value) {
    let keys: Vec<&str> = path.split('.').collect();
    let (last, parents) = keys.split_last().expect("a path has at least one key");
    let mut node = cfg;
    for key in parents {
        let key = field_key(node, key);
        node = &mut node[key.as_ref()];
        if !node.is_object() {
            *node = json!({});
        }
    }
    let key = field_key(node, last);
    node[key.as_ref()] = value;
}

pub fn build(form: &Form) -> Result<Value, String> {
    let mut cfg = json!({});
    for field in FIELDS {
        if !visible(field, form) {
            continue;
        }
        match field {
            // An emptied number input posts "". Storing it would serialise as
            // null, which the renderer rejects; absent is what "no value" means.
            Field::Number { path, .. } => {
                if let Some(raw) = get(form, path).filter(|v| !v.is_empty()) {
                    set(&mut cfg, path, parse_number(field, raw)?.into());
                }
            }
            Field::Enum { path, .. } => {
                if let Some(v) = get(form, path) {
                    set(&mut cfg, path, json!(v));
                }
            }
            // a oneof: only the chosen branch is ever created
            Field::Choice { path, def, .. } => {
                let branch = get(form, path).unwrap_or(def);
                set(&mut cfg, &format!("{path}.{branch}"), json!({}));
            }
            // an unchecked checkbox is not posted at all -- HTML's own semantics
            Field::Flag { path, .. } => {
                if get(form, path).is_some() {
                    set(&mut cfg, path, json!(true));
                }
            }
            Field::Toggle { path, .. } => {
                if get(form, path).is_some() {
                    set(&mut cfg, path, json!({}));
                }
            }
            Field::Color { path, def, .. } => {
                if let Some(v) = get(form, path) {
                    let alpha = picker_alpha(Some(form), path, def).unwrap_or("");
                    set(&mut cfg, path, json!(format!("{v}{alpha}")));
                }
            }
        }
    }
    Ok(cfg)
}

#[cfg(all(test, feature = "editor"))]
mod tests {
    use super::*;
    use serde_json::json;

    fn build(form: &Form) -> Value {
        super::build(form).unwrap()
    }

    fn form(pairs: &[(&str, &str)]) -> Form {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect()
    }

    /// What the browser posts once every control has been rendered and none
    /// touched. Hidden controls are included, because `display: none` inputs are
    /// still submitted. It is not the minimal `{}` the TypeScript built, but
    /// the renderer produces byte-identical output for both -- every value here
    /// is a proto3 zero or the renderer's own default.
    fn defaults() -> Form {
        let mut f = form(&[
            ("seed", "0"),
            ("background", "trihex"),
            ("background.trihex.motion", "STATIC"),
            ("background.trihex.image", "NONE"),
            ("background.summit.snow", "FLURRY"),
            ("background.treeline.snow", "FLURRY"),
            ("background.halfpipe.snow", "FLURRY"),
            ("icon", "hexatri"),
            ("icon.hexatri.motion", "ROTATE"),
            ("icon.punk.eyes", "STILL"),
            ("icon.park.beanie.follow", "on"),
            ("icon.park.beanie", "#e63946"),
            ("zine.spot", "#e63946"),
            ("overlay.matrix.angle", "0"),
            ("overlay.matrix.color", "#395e53"),
            ("res", "1080p"),
            ("res-custom", ""),
        ]);
        for g in ["punk", "park", "local"] {
            for (k, v) in [
                ("gear", "BOARD"),
                ("spin_rpm", "8"),
                ("motion", "STILL"),
                ("bpm", "96"),
            ] {
                f.push((format!("icon.{g}.rider.{k}"), v.into()));
            }
        }
        f
    }

    /// `defaults()` with `pairs` replacing (or adding) those keys; a value of
    /// `None` removes the key.
    fn with(pairs: &[(&str, Option<&str>)]) -> Form {
        let mut f = defaults();
        for (k, v) in pairs {
            f.retain(|(key, _)| key != k);
            if let Some(v) = v {
                f.push(((*k).to_string(), (*v).to_string()));
            }
        }
        f
    }

    fn field(path: &str) -> &'static Field {
        FIELDS.iter().find(|f| f.path() == path).unwrap()
    }

    #[test]
    fn parses_a_urlencoded_body() {
        let f = parse("seed=7&background.trihex.motion=SCAN&res-custom=800x600");
        assert_eq!(get(&f, "seed"), Some("7"));
        assert_eq!(get(&f, "background.trihex.motion"), Some("SCAN"));
        assert_eq!(get(&f, "res-custom"), Some("800x600"));
        assert_eq!(get(&f, "nothing"), None);
    }

    #[test]
    fn an_untouched_form_is_the_default_config() {
        assert_eq!(
            build(&defaults()),
            json!({
                "seed": 0,
                "background": { "trihex": { "motion": "STATIC", "image": "NONE" } },
                "icon": { "hexatri": { "motion": "ROTATE" } }
            })
        );
    }

    #[test]
    fn an_empty_number_omits_its_key() {
        let f = with(&[("seed", Some(""))]);
        assert!(
            build(&f).get("seed").is_none(),
            "an emptied field means absent, not null"
        );
    }

    #[test]
    fn every_flag_and_an_own_beanie_render() {
        for head in ["punk", "park", "local"] {
            let prefix = format!("icon.{head}.");
            let flags: Vec<&str> = FIELDS
                .iter()
                .filter_map(|f| match f {
                    Field::Flag { path, .. } if path.starts_with(&prefix) => Some(*path),
                    _ => None,
                })
                .collect();
            let mut pairs: Vec<(&str, Option<&str>)> = vec![("icon", Some(head))];
            pairs.extend(flags.iter().map(|p| (*p, Some("on"))));
            if head == "park" {
                pairs.push(("icon.park.beanie.follow", None));
                pairs.push(("icon.park.beanie", Some("#112233")));
            }
            let cfg = build(&with(&pairs));
            for p in &flags {
                let pointer = format!("/{}", p.replace('.', "/"));
                assert_eq!(cfg.pointer(&pointer), Some(&json!(true)), "{p}");
            }
            bgsvg::render_to_string(&cfg.to_string(), 320, 180)
                .unwrap_or_else(|e| panic!("{head}: {e:?}"));
        }
    }

    #[test]
    fn a_flag_sends_true_and_an_unchecked_one_nothing() {
        let cfg = build(&with(&[
            ("icon", Some("punk")),
            ("icon.punk.crest_wave", Some("on")),
        ]));
        assert_eq!(cfg["icon"]["punk"]["crest_wave"], json!(true));
        assert!(cfg["icon"]["punk"].get("chatter").is_none());
    }

    #[test]
    fn a_head_brings_its_rider_and_nothing_from_the_others() {
        let cfg = build(&with(&[
            ("icon", Some("park")),
            ("icon.punk.rider.bpm", Some("120")),
        ]));
        assert_eq!(
            cfg["icon"],
            json!({ "park": { "rider": { "gear": "BOARD", "spin_rpm": 8, "motion": "STILL", "bpm": 96 } } })
        );
    }

    #[test]
    fn the_beanie_follows_the_spot_until_unchecked() {
        let cfg = build(&with(&[("icon", Some("park"))]));
        assert!(cfg["icon"]["park"].get("beanie").is_none());
        let cfg = build(&with(&[
            ("icon", Some("park")),
            ("icon.park.beanie.follow", None),
            ("icon.park.beanie", Some("#112233")),
        ]));
        assert_eq!(cfg["icon"]["park"]["beanie"], json!("#112233"));
    }

    #[test]
    fn spot_ink_is_sent_only_with_a_zine_item() {
        assert!(build(&defaults()).get("zine").is_none());
        let cfg = build(&with(&[("background", Some("summit"))]));
        assert_eq!(cfg["zine"], json!({ "spot": "#e63946" }));
        let cfg = build(&with(&[("icon", Some("punk"))]));
        assert_eq!(cfg["zine"]["spot"], json!("#e63946"));
    }

    #[test]
    fn an_emptied_rider_number_is_omitted() {
        let cfg = build(&with(&[
            ("icon", Some("punk")),
            ("icon.punk.rider.bpm", Some("")),
        ]));
        assert!(cfg["icon"]["punk"]["rider"].get("bpm").is_none());
    }

    #[test]
    fn an_unchecked_toggle_omits_the_whole_subtree() {
        // the browser does not post an unchecked checkbox at all
        assert!(build(&defaults()).get("overlay").is_none());
    }

    #[test]
    fn a_checked_toggle_brings_its_branch_and_its_fields() {
        let f = with(&[("overlay.matrix", Some("on"))]);
        assert_eq!(
            build(&f)["overlay"]["matrix"],
            json!({ "angle": 0, "color": "#395e53b3" })
        );
    }

    #[test]
    fn the_colour_picker_keeps_the_schema_alpha() {
        let f = with(&[
            ("overlay.matrix", Some("on")),
            ("overlay.matrix.color", Some("#ff0000")),
        ]);
        assert_eq!(build(&f)["overlay"]["matrix"]["color"], json!("#ff0000b3"));
    }

    #[test]
    fn choosing_ship_replaces_the_hexatri_branch_and_drops_its_fields() {
        let cfg = build(&with(&[("icon", Some("ship"))]));
        assert_eq!(cfg["icon"], json!({ "ship": {} }));
        assert!(cfg["icon"].get("hexatri").is_none());
    }

    #[test]
    fn visible_hides_hexatri_fields_when_ship_is_chosen() {
        let motion = field("icon.hexatri.motion");
        assert!(visible(motion, &defaults()));
        assert!(!visible(motion, &with(&[("icon", Some("ship"))])));
        // an absent `icon` means the default branch, which is hexatri -- the
        // control shows checked, so the field it governs must show too
        assert!(visible(motion, &form(&[])));
    }

    #[test]
    fn visible_hides_rain_fields_when_the_toggle_is_off() {
        let angle = field("overlay.matrix.angle");
        assert!(!visible(angle, &form(&[])));
        assert!(visible(angle, &form(&[("overlay.matrix", "on")])));
        // the toggle itself is never hidden by its own state
        assert!(visible(field("overlay.matrix"), &form(&[])));
    }

    #[test]
    fn a_ground_s_snow_shows_only_under_that_ground() {
        let snow = field("background.summit.snow");
        assert!(visible(snow, &with(&[("background", Some("summit"))])));
        assert!(!visible(snow, &with(&[("background", Some("treeline"))])));
        assert!(!visible(snow, &form(&[])));
    }

    /// The beanie is checked-to-follow by default, which `page` renders when
    /// there is no form. `build` reads an unposted follow checkbox as
    /// unchecked, so a request with no form at all would send the picker's
    /// colour. That request is the first GET, and its icon is hexatri, so the
    /// beanie is not visible and the gap cannot be reached. This pins that.
    #[test]
    fn the_first_get_cannot_reach_the_follow_gap() {
        assert!(build(&Form::new()).pointer("/icon/park").is_none());
    }

    /// Every ground with every head, with and without rain: the mapping is
    /// wrong in a way no assertion above would catch if the renderer rejects
    /// what it builds.
    #[test]
    fn every_ground_and_head_renders() {
        let (
            Field::Choice {
                branches: grounds, ..
            },
            Field::Choice {
                branches: heads, ..
            },
        ) = (field("background"), field("icon"))
        else {
            panic!("background and icon are choices")
        };
        for ground in *grounds {
            for head in *heads {
                for rain in [None, Some("on")] {
                    let f = with(&[
                        ("background", Some(ground)),
                        ("icon", Some(head)),
                        ("overlay.matrix", rain),
                    ]);
                    let cfg = build(&f).to_string();
                    bgsvg::render_to_string(&cfg, 320, 180)
                        .unwrap_or_else(|e| panic!("{cfg} was rejected: {e}"));
                }
            }
        }
    }

    #[test]
    fn a_mixed_scene_is_the_same_on_either_mood_tab() {
        let scene = |mood| {
            build(&with(&[
                ("icon", Some("park")),
                ("overlay.matrix", Some("on")),
                ("mood", mood),
            ]))
        };
        assert_eq!(scene(Some("blueprint")), scene(None));
        assert_eq!(scene(Some("zine")), scene(None));
    }
}
