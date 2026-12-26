//! The view model. Every control is resolved to exactly what the template
//! prints, so the template branches on a variant and never computes.

use crate::cfg::{Form, follow_key, get, picker_alpha};
use crate::mapping::Source;
use crate::schema::{FIELDS, Field, Gate, Item, gates, item, rows_with};
use askama::Template;
use std::fmt::Write;
use wallpaper_studio_svg::mood::{MOODS, Mood};

fn label(path: &str) -> &'static str {
    match path {
        "seed" => "Seed",
        "background" => "Background",
        "background.trihex.motion" => "Background motion",
        "background.trihex.image" => "Background image",
        "background.summit.snow" | "background.treeline.snow" | "background.halfpipe.snow" => {
            "Snow"
        }
        "icon" => "Icon",
        "icon.hexatri.motion" => "Icon motion",
        "icon.punk.rider.gear" | "icon.park.rider.gear" | "icon.local.rider.gear" => "Gear",
        "icon.punk.rider.spin_rpm" | "icon.park.rider.spin_rpm" | "icon.local.rider.spin_rpm" => {
            "Spin (turns a minute)"
        }
        "icon.punk.rider.counter_clockwise"
        | "icon.park.rider.counter_clockwise"
        | "icon.local.rider.counter_clockwise" => "Spin counter-clockwise",
        "icon.punk.rider.motion" | "icon.park.rider.motion" | "icon.local.rider.motion" => {
            "Head motion"
        }
        "icon.punk.rider.bpm" | "icon.park.rider.bpm" | "icon.local.rider.bpm" => "Beat (bpm)",
        "icon.punk.crest_wave" => "Crest wave",
        "icon.punk.rainbow_flow" => "Rainbow flow",
        "icon.punk.chatter" => "Chatter",
        "icon.punk.eyes" => "Eyes",
        "icon.park.pompom" => "Pompom",
        "icon.park.lens_flow" => "Lens flow",
        "icon.park.glint" | "icon.local.glint" => "Glint",
        "icon.park.breath" | "icon.local.breath" => "Breath",
        "icon.park.beanie" => "Beanie",
        "icon.local.beard_wind" => "Beard wind",
        "icon.local.frost" => "Frost",
        "zine.spot" => "Spot ink",
        "overlay.matrix" => "Matrix rain",
        "overlay.matrix.angle" => "Rain angle",
        "overlay.matrix.color" => "Rain colour",
        _ => panic!("missing editor label for {path}"),
    }
}

/// `f-background-trihex-motion`, `f-icon-ship` -- the ids the CSS uses.
fn id(path: &str, value: Option<&str>) -> String {
    let base = format!("f-{}", path.replace('.', "-"));
    match value {
        Some(v) => format!("{base}-{v}"),
        None => base,
    }
}

/// The DOM id of the control that switches an item on: the branch's radio,
/// or the toggle's checkbox.
fn item_id(item: Item) -> String {
    match item {
        Item::Branch { choice, branch, .. } => id(choice, Some(branch)),
        Item::Toggle(t) => id(t, None),
    }
}

/// Selector on #controls when a gate is closed, and the rows it hides.
fn closed_gate(gate: Gate) -> (String, String) {
    match gate {
        Gate::Item(i) => (
            format!(":not(:has(#{}:checked))", item_id(i)),
            format!("[data-field^=\"{}.\"]", i.path()),
        ),
        Gate::Mood { block, moods } => {
            let ids: Vec<String> = rows_with(moods)
                .filter_map(item)
                .map(|i| format!("#{}", item_id(i)))
                .collect();
            (
                format!(":not(:has(:is({}):checked))", ids.join(", ")),
                format!("[data-field^=\"{block}.\"]"),
            )
        }
        Gate::Unfollowed(p) => (
            format!(":has(#{}:checked)", id(&follow_key(p), None)),
            format!("[data-field=\"{p}\"]"),
        ),
    }
}

/// One `display: none` rule per distinct gate, in first-seen order. This is
/// `cfg::visible` stated as CSS: within a tab, only an active scene item's
/// settings should show. The form is never
/// re-rendered on a keystroke, so only the browser can react to a click.
fn visibility_css() -> String {
    let mut seen = Vec::new();
    let mut css = String::new();
    for gate in FIELDS.iter().flat_map(gates) {
        if seen.contains(&gate) {
            continue;
        }
        seen.push(gate);
        let (cond, target) = closed_gate(gate);
        writeln!(css, "#controls{cond} {target} {{ display: none }}").unwrap();
    }
    css
}

/// Hide each catalogue entry and its settings outside the tabs it belongs
/// to. Hidden controls remain in the form, including checked scene items.
fn mood_tab_css() -> String {
    let mut css = String::new();
    for (key, moods) in MOODS {
        let tabs: Vec<_> = moods
            .iter()
            .map(|m| format!("#mood-{}:checked", m.as_str()))
            .collect();
        let mut targets = format!(r#"[data-field^="{key}."]"#);
        match item(key) {
            Some(i @ Item::Branch { .. }) => {
                let radio = item_id(i);
                write!(targets, ", #{radio}, #{radio} + label").unwrap();
            }
            Some(Item::Toggle(_)) => write!(targets, r#", [data-field="{key}"]"#).unwrap(),
            None => {} // mood-wide settings have no control of their own
        }
        writeln!(
            css,
            "#cfg:not(:has({})) :is({targets}) {{ display: none }}",
            tabs.join(", ")
        )
        .unwrap();
    }
    css
}

/// The dock's visibility rules. Printed unescaped in `<head>`: every name in
/// it is a `FIELDS` or `MOODS` string, checked selector-safe by a test.
pub fn style() -> String {
    visibility_css() + &mood_tab_css()
}

/// The tab is form state, not scene state: full-page posts keep it, while
/// `cfg::build` ignores it.
pub fn moods(form: Option<&Form>) -> Vec<Opt> {
    let posted = form.and_then(|f| get(f, "mood"));
    let active = Mood::ALL
        .into_iter()
        .find(|m| Some(m.as_str()) == posted)
        .unwrap_or(Mood::Blueprint);
    Mood::ALL
        .iter()
        .map(|m| Opt {
            id: format!("mood-{}", m.as_str()),
            value: m.as_str().to_string(),
            checked: *m == active,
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
        step: &'static str,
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
        alpha: Option<String>,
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
        .map(|field| {
            let label = label(field.path());
            match field {
                Field::Number {
                    path,
                    min,
                    max,
                    def,
                } => Control::Number {
                    id: id(path, None),
                    name: path,
                    label,
                    min: *min,
                    max: *max,
                    step: if field.integral() { "1" } else { "any" },
                    value: value(path)
                        .map(str::to_string)
                        .unwrap_or_else(|| def.to_string()),
                },
                Field::Enum { path, values, def }
                | Field::Choice {
                    path,
                    branches: values,
                    def,
                } => radios(path, label, values, value(path).unwrap_or(def)),
                Field::Toggle { path, def } => Control::Toggle {
                    id: id(path, None),
                    name: path,
                    label,
                    checked: match form {
                        Some(f) => get(f, path).is_some(),
                        None => *def,
                    },
                },
                Field::Flag { path } => Control::Toggle {
                    id: id(path, None),
                    name: path,
                    label,
                    checked: value(path).is_some(),
                },
                Field::Color { path, def, follow } => {
                    // the posted value is #rrggbb; the output shows the value the
                    // config will carry, from the function that builds it, so the
                    // two cannot disagree
                    let alpha = picker_alpha(form, path, def);
                    let swatch = value(path).unwrap_or(&def[..7]);
                    let full = format!("{swatch}{}", alpha.unwrap_or(""));
                    Control::Color {
                        id: id(path, None),
                        name: path,
                        label,
                        swatch: swatch.into(),
                        alpha: alpha.map(str::to_owned),
                        full,
                        // checked on a first GET, else as posted: unchecked
                        // checkboxes are not sent
                        // its id comes from its form key, as every control's does
                        follow: follow.then_some("Beanie follows spot ink").map(|label| {
                            let name = follow_key(path);
                            Follow {
                                id: id(&name, None),
                                checked: form.is_none_or(|f| get(f, &name).is_some()),
                                name,
                                label,
                            }
                        }),
                    }
                }
            }
        })
        .collect()
}

pub const SOURCES: &[Source] = &[
    Source::Cpu,
    Source::Ram,
    Source::Gpu,
    Source::Battery,
    Source::Upload,
    Source::Download,
    Source::Temperature,
    Source::Daylight,
];

pub fn source_display(source: Source) -> (&'static str, &'static str, &'static str) {
    match source {
        Source::Cpu => ("cpu", "CPU", "%"),
        Source::Ram => ("ram", "RAM", "%"),
        Source::Gpu => ("gpu", "GPU", "%"),
        Source::Battery => ("battery", "Battery", "%"),
        Source::Upload => ("upload", "Upload", " Mbit/s"),
        Source::Download => ("download", "Download", " Mbit/s"),
        Source::Temperature => ("temperature", "Temperature", " °C"),
        Source::Daylight => ("daylight", "Daylight", "%"),
    }
}

pub struct Socket {
    path: &'static str,
    inactive_when: String,
    consumers: String,
    label: &'static str,
    kind: &'static str,
    choices: String,
    min: i64,
    max: i64,
    default: String,
    step: &'static str,
}

pub struct Patch {
    open: bool,
    state: String,
    cables: String,
    sockets: Vec<Socket>,
    sources: Vec<(&'static str, &'static str, &'static str, String)>,
}

pub fn patch(f: &Form) -> Patch {
    let sockets = FIELDS
        .iter()
        .filter(|f| f.bindable())
        .map(|field| {
            let label = label(field.path());
            let (kind, choices, min, max, default) = match field {
                Field::Number { min, max, def, .. } => {
                    ("range", String::new(), *min, *max, def.to_string())
                }
                Field::Color { def, .. } => ("color_ramp", String::new(), 0, 0, def.to_string()),
                Field::Flag { .. } => ("threshold", "false true".into(), 0, 0, "false".into()),
                Field::Enum { values, def, .. } => {
                    ("threshold", values.join(" "), 0, 0, def.to_string())
                }
                _ => unreachable!("structural controls are not sockets"),
            };
            Socket {
                path: field.path(),
                consumers: serde_json::to_string(&crate::effects::consumers(field.path())).unwrap(),
                // As in bindings::selectors, a cable may supply a following color.
                inactive_when: gates(field)
                    .into_iter()
                    .filter(|g| !matches!(g, Gate::Unfollowed(_)))
                    .map(|g| closed_gate(g).0)
                    .collect::<Vec<_>>()
                    .join(", "),
                label,
                kind,
                choices,
                min,
                max,
                default,
                step: if field.integral() { "1" } else { "any" },
            }
        })
        .collect();
    Patch {
        open: get(f, "view") == Some("patch"),
        state: get(f, "sim-state").unwrap_or("ON_BATTERY").into(),
        cables: get(f, "cables").unwrap_or("{}").into(),
        sockets,
        sources: SOURCES
            .iter()
            .map(|source| {
                let (id, label, unit) = source_display(*source);
                (
                    id,
                    label,
                    unit,
                    get(f, &format!("sim-{id}")).unwrap_or("").to_owned(),
                )
            })
            .collect(),
    }
}

#[derive(Template)]
#[template(path = "page.html")]
pub struct Page {
    pub token: &'static str,
    pub draft: String,
    pub reopen: bool,
    pub patch: Patch,
    /// "dark", "light", or "" when no cookie has been set yet
    pub theme: &'static str,
    pub controls: Vec<Control>,
    pub resolutions: &'static [(&'static str, (u32, u32))],
    pub res: String,
    pub res_custom: String,
    /// "" means the banner is hidden
    pub error: String,
    pub export_error: String,
    /// where a download was just saved; "" means it says nothing
    pub saved: String,
    pub svg: String,
    /// `style()`: CSS generated from the schema's gates
    pub style: String,
    /// One tab per mood, with exactly one selected
    pub moods: Vec<Opt>,
}

pub struct RouteGroup {
    pub label: &'static str,
    pub reading: String,
    pub targets: Vec<RouteTarget>,
}

pub struct RouteTarget {
    pub path: String,
    pub value: String,
    pub inactive: bool,
}

#[derive(Template)]
#[template(path = "preview.html")]
pub struct Preview {
    pub connections: std::collections::BTreeMap<&'static str, RouteGroup>,
    pub patch: bool,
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
    fn every_semantic_field_has_an_editor_label() {
        for f in FIELDS {
            assert!(!label(f.path()).is_empty(), "{}", f.path());
        }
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
        let html = render_page("dark", "<svg id=\"x\"/>");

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
        let html = render_page("", "");
        assert!(html.contains("<html lang=\"en\">"), "{html}");
        // not `contains("data-theme")`: that also matches the unrelated
        // `data-theme-name` on each of the two theme buttons
        assert!(!html.contains("data-theme=\""), "{html}");
    }

    #[test]
    fn the_error_banner_shows_and_escapes_what_the_renderer_said() {
        let html = Preview {
            connections: Default::default(),
            patch: false,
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

    /// The first-GET page, with this theme and this render.
    fn render_page(theme: &'static str, svg: &str) -> String {
        Page {
            token: "test",
            draft: String::new(),
            reopen: false,
            patch: patch(&Form::new()),
            theme,
            controls: controls(None),
            resolutions: &wallpaper_studio_svg::params::RESOLUTIONS,
            res: "1080p".into(),
            res_custom: String::new(),
            error: String::new(),
            export_error: String::new(),
            saved: String::new(),
            svg: svg.into(),
            style: style(),
            moods: moods(None),
        }
        .render()
        .expect("the page template renders")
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
        let css = style();
        let rule = css
            .lines()
            .find(|l| l.ends_with(r#"[data-field^="zine."] { display: none }"#))
            .expect("a rule for the zine block");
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
        names.extend(
            wallpaper_studio_svg::mood::Mood::ALL
                .iter()
                .map(|m| m.as_str()),
        );
        for n in names {
            assert!(safe(n), "{n:?} is not selector-safe");
        }
    }

    #[test]
    fn the_page_carries_the_generated_style_unescaped() {
        let html = render_page("", "");
        let (_, style) = html.split_once("<style>").unwrap();
        let (style, _) = style.split_once("</style>").unwrap();
        assert!(style.contains(r#"[data-field^="icon.punk."]"#), "{style}");
        assert!(!style.contains("&#34;"), "{style}");
    }

    #[test]
    fn exactly_one_mood_opens_even_with_a_missing_or_unknown_tab() {
        for (body, expected) in [
            ("", "blueprint"),
            ("mood=other", "blueprint"),
            ("mood=zine", "zine"),
        ] {
            let tabs = moods(Some(&crate::cfg::parse(body)));
            let selected: Vec<_> = tabs
                .iter()
                .filter(|o| o.checked)
                .map(|o| o.value.as_str())
                .collect();
            assert_eq!(selected, [expected]);
        }
        let html = render_page("", "");
        assert!(
            html.contains(
                r#"type="radio" id="mood-blueprint" name="mood" value="blueprint" checked"#
            )
        );
        assert!(html.contains(r#"type="radio" id="mood-zine" name="mood" value="zine">"#));
    }

    #[test]
    fn leaving_a_mood_hides_its_choices_and_settings_even_when_in_the_scene() {
        let css = style();
        for (mood, selector) in [
            ("blueprint", "#f-icon-hexatri + label"),
            ("blueprint", r#"[data-field^="icon.hexatri."]"#),
            ("blueprint", r#"[data-field="overlay.matrix"]"#),
            ("blueprint", r#"[data-field^="overlay.matrix."]"#),
            ("zine", r#"[data-field^="zine."]"#),
        ] {
            let outside_tab = format!("#cfg:not(:has(#mood-{mood}:checked))");
            assert!(
                css.lines()
                    .any(|rule| rule.starts_with(&outside_tab) && rule.contains(selector)),
                "{selector}"
            );
        }
    }

    #[test]
    fn switching_mood_tabs_does_not_trigger_a_preview() {
        let html = render_page("", "");
        assert!(html.contains("from:#controls, input delay:100ms from:#export\""));
        assert!(!html.contains("from:#cfg"));
    }
}
