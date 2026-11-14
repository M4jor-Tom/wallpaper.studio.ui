//! The view model. Every control is resolved to exactly what the template
//! prints, so the template branches on a variant and never computes.

use crate::cfg::{Form, follow_key, get, with_alpha};
use crate::schema::{FIELDS, Field};
use askama::Template;

/// `f-background-motion`, `f-icon-ship` -- the ids the CSS uses.
pub(crate) fn id(path: &str, value: Option<&str>) -> String {
    let base = format!("f-{}", path.replace('.', "-"));
    match value {
        Some(v) => format!("{base}-{v}"),
        None => base,
    }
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
                        id: format!("{}-follow", id(path, None)),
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
            "aria-label=\"Theme: Blueprint. Switch.\">Blueprint<",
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
}
