//! The view model. Every control is resolved to exactly what the template
//! prints, so the template branches on a variant and never computes.

use crate::cfg::{Form, follow_key, get, with_alpha};
use crate::schema::{FIELDS, Field, Gate, gates};
use askama::Template;
use bgsvg::mood::{MOODS, Mood};
use std::fmt::Write;
use std::sync::LazyLock;

/// `f-background-trihex-motion`, `f-icon-ship` -- the ids the CSS uses.
/// The DOM id of a colour's "follow" checkbox.
pub(crate) fn follow_id(path: &str) -> String {
    format!("{}-follow", id(path, None))
}

pub(crate) fn id(path: &str, value: Option<&str>) -> String {
    let base = format!("f-{}", path.replace('.', "-"));
    match value {
        Some(v) => format!("{base}-{v}"),
        None => base,
    }
}

/// The DOM id of a `MOODS` key that is a `Choice` branch or a `Toggle`, and
/// `None` for a mood block, which has no control of its own.
pub(crate) fn item_id(key: &str) -> Option<String> {
    FIELDS.iter().find_map(|f| match f {
        Field::Choice { path, branches, .. } => branches
            .iter()
            .find(|b| key.strip_prefix(path).and_then(|r| r.strip_prefix('.')) == Some(**b))
            .map(|b| id(path, Some(b))),
        Field::Toggle { path, .. } if *path == key => Some(id(path, None)),
        _ => None,
    })
}

/// One `display: none` rule per distinct gate, in first-seen order. This is
/// `cfg::visible` stated as CSS: both read `gates`, so what the reader sees
/// and what reaches the renderer cannot disagree. The form is never
/// re-rendered on a keystroke, so only the browser can react to a click.
fn visibility_css() -> String {
    let mut seen = Vec::new();
    let mut css = String::new();
    for gate in FIELDS.iter().flat_map(gates) {
        if seen.contains(&gate) {
            continue;
        }
        seen.push(gate);
        let (cond, target) = match gate {
            Gate::Branch { choice, branch, .. } => (
                format!(":not(:has(#{}:checked))", id(choice, Some(branch))),
                format!("[data-field^=\"{choice}.{branch}.\"]"),
            ),
            Gate::Toggle(t) => (
                format!(":not(:has(#{}:checked))", id(t, None)),
                format!("[data-field^=\"{t}.\"]"),
            ),
            Gate::Mood { block, moods } => {
                let ids: Vec<String> = MOODS
                    .iter()
                    .filter(|(_, ms)| ms.iter().any(|m| moods.contains(m)))
                    .filter_map(|(k, _)| item_id(k))
                    .map(|i| format!("#{i}"))
                    .collect();
                (
                    format!(":not(:has(:is({}):checked))", ids.join(", ")),
                    format!("[data-field^=\"{block}.\"]"),
                )
            }
            Gate::Unfollowed(p) => (
                format!(":has(#{}:checked)", follow_id(p)),
                format!("[data-field=\"{p}\"]"),
            ),
        };
        writeln!(css, "#controls{cond} {target} {{ display: none }}").unwrap();
    }
    css
}

/// The mood filter: an option or toggle only some moods use is hidden unless
/// one of those moods is on, and unless it is itself checked -- so a scene
/// that already uses it never loses the control that shows it. With every
/// mood off the rule matches the same, which leaves the checked options.
/// Like `visibility_css` it is CSS only: ticking a mood changes nothing the
/// renderer sees.
fn mood_filter_css() -> String {
    let mut css = String::new();
    for (key, moods) in MOODS {
        let Some(x) = item_id(key) else { continue };
        let toggles: Vec<String> = moods
            .iter()
            .map(|m| format!("#mood-{}", m.as_str()))
            .collect();
        let off = format!("#cfg:not(:has(:is({}):checked))", toggles.join(", "));
        let is_toggle = FIELDS
            .iter()
            .any(|f| matches!(f, Field::Toggle { path, .. } if path == key));
        if is_toggle {
            writeln!(
                css,
                "{off} [data-field=\"{key}\"]:not(:has(#{x}:checked)) {{ display: none }}"
            )
            .unwrap();
        } else {
            writeln!(
                css,
                "{off} :is(#{x}:not(:checked), #{x}:not(:checked) + label) {{ display: none }}"
            )
            .unwrap();
        }
    }
    css
}

/// The dock's visibility rules, built once. Printed unescaped in `<head>`:
/// every name in it is a `FIELDS` or `MOODS` string, checked selector-safe by
/// a test.
pub fn style() -> &'static str {
    static STYLE: LazyLock<String> = LazyLock::new(|| visibility_css() + &mood_filter_css());
    &STYLE
}

/// One toggle per mood. They are plain checkboxes of the form so a theme
/// press, which re-renders from the posted form, keeps them; `cfg::build`
/// never reads `mood`.
pub fn moods(form: Option<&Form>) -> Vec<Opt> {
    Mood::ALL
        .iter()
        .map(|m| Opt {
            id: format!("mood-{}", m.as_str()),
            value: m.as_str().to_string(),
            checked: form.is_none_or(|f| f.iter().any(|(k, v)| k == "mood" && v == m.as_str())),
        })
        .collect()
}

pub struct Opt {
    pub id: String,
    pub value: String,
    pub checked: bool,
}

/// The checkbox that makes a colour follow something else.
pub struct Follow {
    pub id: String,
    pub name: String,
    pub label: &'static str,
    pub checked: bool,
}

pub enum Control {
    Number {
        id: String,
        name: &'static str,
        label: &'static str,
        min: i64,
        max: i64,
        step: i64,
        value: String,
    },
    Seg {
        name: &'static str,
        label: &'static str,
        options: Vec<Opt>,
    },
    Toggle {
        id: String,
        name: &'static str,
        label: &'static str,
        checked: bool,
    },
    Color {
        id: String,
        name: &'static str,
        label: &'static str,
        swatch: String,
        full: String,
        follow: Option<Follow>,
    },
}

fn radios(
    path: &'static str,
    label: &'static str,
    values: &[&'static str],
    current: &str,
) -> Control {
    Control::Seg {
        name: path,
        label,
        options: values
            .iter()
            .map(|v| Opt {
                id: id(path, Some(v)),
                value: (*v).to_string(),
                checked: *v == current,
            })
            .collect(),
    }
}

/// `None` renders the schema's defaults -- a first GET, where no form has been
/// posted yet. `Some(form)` renders what the reader last sent back.
pub fn controls(form: Option<&Form>) -> Vec<Control> {
    let value = |path: &str| form.and_then(|f| get(f, path));
    FIELDS
        .iter()
        .map(|field| match field {
            Field::Number {
                path,
                label,
                min,
                max,
                step,
                def,
            } => Control::Number {
                id: id(path, None),
                name: path,
                label,
                min: *min,
                max: *max,
                step: *step,
                value: value(path)
                    .map(str::to_string)
                    .unwrap_or_else(|| def.to_string()),
            },
            Field::Enum {
                path,
                label,
                values,
                def,
            } => radios(path, label, values, value(path).unwrap_or(def)),
            Field::Choice {
                path,
                label,
                branches,
                def,
            } => radios(path, label, branches, value(path).unwrap_or(def)),
            Field::Toggle { path, label, def } => Control::Toggle {
                id: id(path, None),
                name: path,
                label,
                checked: match form {
                    Some(f) => get(f, path).is_some(),
                    None => *def,
                },
            },
            Field::Flag { path, label } => Control::Toggle {
                id: id(path, None),
                name: path,
                label,
                checked: value(path).is_some(),
            },
            Field::Color {
                path,
                label,
                def,
                follow: follow_label,
            } => {
                // the posted value is #rrggbb; the output shows the value the
                // config will carry, from the function that builds it, so the
                // two cannot disagree
                let full = value(path)
                    .map(|v| with_alpha(v, def))
                    .unwrap_or_else(|| def.to_string());
                Control::Color {
                    id: id(path, None),
                    name: path,
                    label,
                    swatch: full.chars().take(7).collect(),
                    full,
                    // checked on a first GET, else as posted: unchecked
                    // checkboxes are not sent
                    follow: follow_label.map(|label| Follow {
                        id: follow_id(path),
                        name: follow_key(path),
                        label,
                        checked: form.is_none_or(|f| get(f, &follow_key(path)).is_some()),
                    }),
                }
            }
        })
        .collect()
}

#[derive(Template)]
#[template(path = "page.html")]
pub struct Page {
    /// "dark", "light", or "" when no cookie has been set yet
    pub theme: &'static str,
    pub controls: Vec<Control>,
    pub resolutions: &'static [(&'static str, (u32, u32))],
    pub res: String,
    pub res_custom: String,
    /// "" means the banner is hidden
    pub error: String,
    pub svg: String,
    /// `style()`: CSS generated from the schema's gates
    pub style: &'static str,
    /// One checkbox per mood; which of them are on is the browser's alone
    pub moods: Vec<Opt>,
}

#[derive(Template)]
#[template(path = "preview.html")]
pub struct Preview {
    pub svg: String,
    pub error: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg<'a>(cs: &'a [Control], name: &str) -> &'a [Opt] {
        cs.iter()
            .find_map(|c| match c {
                Control::Seg {
                    name: n, options, ..
                } if *n == name => Some(options.as_slice()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no segmented control named {name}"))
    }

    #[test]
    fn every_group_checks_its_schema_default() {
        let cs = controls(None);
        for f in FIELDS {
            let (Field::Enum { path, def, .. } | Field::Choice { path, def, .. }) = f else {
                continue;
            };
            let checked: Vec<&str> = seg(&cs, path)
                .iter()
                .filter(|o| o.checked)
                .map(|o| o.value.as_str())
                .collect();
            assert_eq!(checked, [*def], "{path}");
        }
    }

    #[test]
    fn a_posted_form_wins_over_the_schema_default() {
        let form: Form = vec![("background.trihex.motion".into(), "SCAN".into())];
        let cs = controls(Some(&form));
        let options = seg(&cs, "background.trihex.motion");
        assert!(options.iter().find(|o| o.value == "SCAN").unwrap().checked);
        assert!(
            !options
                .iter()
                .find(|o| o.value == "STATIC")
                .unwrap()
                .checked
        );
    }

    #[test]
    fn the_colour_swatch_drops_the_alpha_and_the_output_keeps_it() {
        let cs = controls(None);
        let Control::Color { swatch, full, .. } = cs.last().unwrap() else {
            panic!("the last field is the colour")
        };
        assert_eq!(swatch, "#395e53");
        assert_eq!(full, "#395e53b3");
    }

    #[test]
    fn the_ids_are_the_ones_the_stylesheet_selects() {
        let cs = controls(None);
        let ids: Vec<String> = cs
            .iter()
            .flat_map(|c| match c {
                Control::Seg { options, .. } => options.iter().map(|o| o.id.clone()).collect(),
                Control::Number { id, .. }
                | Control::Toggle { id, .. }
                | Control::Color { id, .. } => {
                    vec![id.clone()]
                }
            })
            .collect();
        // assets/styles.css selects both of these by id
        assert!(ids.contains(&"f-icon-ship".to_string()), "{ids:?}");
        assert!(ids.contains(&"f-overlay-matrix".to_string()), "{ids:?}");
    }

    #[test]
    fn the_page_renders_the_markup_the_stylesheet_expects() {
        let html = Page {
            theme: "dark",
            controls: controls(None),
            resolutions: &bgsvg::params::RESOLUTIONS,
            res: "1080p".into(),
            res_custom: String::new(),
            error: String::new(),
            svg: "<svg id=\"x\"/>".into(),
            style: style(),
            moods: moods(None),
        }
        .render()
        .expect("the page template renders");

        for needle in [
            "<html lang=\"en\" data-theme=\"dark\">",
            "id=\"stage\"",
            "hx-post=\"/preview\"",
            "<form id=\"cfg\" method=\"post\"",
            "id=\"f-icon-ship\"",
            "name=\"background.trihex.motion\"",
            "id=\"f-overlay-matrix\"",
            "formaction=\"/theme\"",
            "formaction=\"/download.svg\"",
            "<option value=\"1080p\" selected>",
            "<svg id=\"x\"/>",
            "id=\"error\" role=\"alert\" hidden",
            "data-theme-name=\"light\"",
            "data-theme-name=\"dark\"",
            "data-field=\"icon.hexatri.motion\"",
            "data-field=\"overlay.matrix.angle\"",
            "id=\"f-icon-park-beanie-follow\"",
            "data-field=\"icon.park.beanie.follow\"",
            "data-field=\"icon.punk.rider.gear\"",
            "data-field=\"zine.spot\"",
            // the visible word alone says neither that this is a theme control
            // nor that pressing it switches anything, and it has to stay
            // inside the accessible name for WCAG 2.5.3
            "aria-label=\"Theme: Light. Switch.\">Light<",
            "aria-label=\"Theme: Void. Switch.\">Void<",
        ] {
            assert!(html.contains(needle), "missing {needle}\n{html}");
        }

        // Implicit submission clicks the first submit button in tree order.
        // Let a theme button get there first and Enter in Custom size flips
        // the palette.
        let default_button = html
            .find("<button type=\"submit\" hidden form=\"cfg\" formaction=\"/\">")
            .expect("a default button before the theme buttons");
        assert!(default_button < html.find("formaction=\"/theme\"").unwrap());
    }

    #[test]
    fn no_theme_cookie_omits_the_attribute_entirely() {
        let html = Page {
            theme: "",
            controls: controls(None),
            resolutions: &bgsvg::params::RESOLUTIONS,
            res: "1080p".into(),
            res_custom: String::new(),
            error: String::new(),
            svg: String::new(),
            style: style(),
            moods: moods(None),
        }
        .render()
        .expect("the page template renders");
        assert!(html.contains("<html lang=\"en\">"), "{html}");
        // not `contains("data-theme")`: that also matches the unrelated
        // `data-theme-name` on each of the two theme buttons
        assert!(!html.contains("data-theme=\""), "{html}");
    }

    #[test]
    fn the_error_banner_shows_and_escapes_what_the_renderer_said() {
        let html = Preview {
            svg: "<svg/>".into(),
            error: "rejected <script>".into(),
        }
        .render()
        .unwrap();
        assert!(html.contains("hx-swap-oob=\"true\""));
        assert!(!html.contains(" hidden"));
        assert!(
            html.contains("&#60;script&#62;"),
            "the message is escaped: {html}"
        );
        assert!(html.contains("<svg/>"), "the render is not: {html}");
    }

    fn line_ending<'a>(css: &'a str, tail: &str) -> &'a str {
        css.lines()
            .find(|l| l.ends_with(tail))
            .unwrap_or_else(|| panic!("no rule ends in {tail}\n{css}"))
    }

    #[test]
    fn the_generated_css_hides_each_branch_s_fields() {
        for line in [
            r##"#controls:not(:has(#f-icon-punk:checked)) [data-field^="icon.punk."] { display: none }"##,
            r##"#controls:not(:has(#f-background-summit:checked)) [data-field^="background.summit."] { display: none }"##,
            r##"#controls:not(:has(#f-overlay-matrix:checked)) [data-field^="overlay.matrix."] { display: none }"##,
        ] {
            assert!(style().lines().any(|l| l == line), "missing {line}");
        }
    }

    #[test]
    fn spot_ink_hides_until_a_zine_item_is_checked() {
        let rule = line_ending(style(), r#"[data-field^="zine."] { display: none }"#);
        assert!(rule.contains("#f-background-summit"), "{rule}");
        assert!(rule.contains("#f-icon-local"), "{rule}");
        assert!(!rule.contains("#f-icon-ship"), "{rule}");
        assert!(!rule.contains("#f-background-trihex"), "{rule}");
    }

    #[test]
    fn the_beanie_picker_hides_while_it_follows() {
        let line = r##"#controls:has(#f-icon-park-beanie-follow:checked) [data-field="icon.park.beanie"] { display: none }"##;
        assert!(style().lines().any(|l| l == line), "{}", style());
    }

    #[test]
    fn every_name_in_the_css_is_selector_safe() {
        let safe = |s: &str| {
            !s.is_empty()
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
        };
        let mut names: Vec<&str> = Vec::new();
        for f in FIELDS {
            names.push(f.path());
            match f {
                Field::Choice { branches, .. } => names.extend(*branches),
                Field::Enum { values, .. } => names.extend(*values),
                _ => {}
            }
        }
        names.extend(MOODS.iter().map(|(k, _)| *k));
        names.extend(bgsvg::mood::Mood::ALL.iter().map(|m| m.as_str()));
        for n in names {
            assert!(safe(n), "{n:?} is not selector-safe");
        }
    }

    #[test]
    fn the_page_carries_the_generated_style_unescaped() {
        let html = Page {
            theme: "",
            controls: controls(None),
            resolutions: &bgsvg::params::RESOLUTIONS,
            res: "1080p".into(),
            res_custom: String::new(),
            error: String::new(),
            svg: String::new(),
            style: style(),
            moods: moods(None),
        }
        .render()
        .unwrap();
        assert!(html.contains(r#"[data-field^="icon.punk."]"#), "{html}");
        assert!(!html.contains("&#34;"), "{html}");
    }

    #[test]
    fn moods_are_all_on_until_a_form_says_otherwise() {
        let on = moods(None);
        assert_eq!(
            on.iter().map(|o| o.value.as_str()).collect::<Vec<_>>(),
            ["blueprint", "zine"]
        );
        assert_eq!(
            on.iter().map(|o| o.id.as_str()).collect::<Vec<_>>(),
            ["mood-blueprint", "mood-zine"]
        );
        assert!(on.iter().all(|o| o.checked));
        let zine = moods(Some(&vec![("mood".into(), "zine".into())]));
        assert_eq!(
            zine.iter().map(|o| o.checked).collect::<Vec<_>>(),
            [false, true]
        );
        assert!(moods(Some(&Form::new())).iter().all(|o| !o.checked));
    }

    #[test]
    fn the_filter_hides_an_unchecked_option_of_a_mood_that_is_off() {
        let css = style();
        for line in [
            "#cfg:not(:has(:is(#mood-blueprint):checked)) :is(#f-icon-ship:not(:checked), #f-icon-ship:not(:checked) + label) { display: none }",
            "#cfg:not(:has(:is(#mood-blueprint):checked)) [data-field=\"overlay.matrix\"]:not(:has(#f-overlay-matrix:checked)) { display: none }",
        ] {
            assert!(css.contains(line), "{line}\n{css}");
        }
    }

    #[test]
    fn a_mood_toggle_does_not_trigger_a_preview() {
        let html = Page {
            theme: "",
            controls: controls(None),
            resolutions: &bgsvg::params::RESOLUTIONS,
            res: "1080p".into(),
            res_custom: String::new(),
            error: String::new(),
            svg: String::new(),
            style: style(),
            moods: moods(None),
        }
        .render()
        .unwrap();
        assert!(html.contains("from:#controls, input delay:100ms from:#export\""));
        assert!(!html.contains("from:#cfg"));
    }
}
