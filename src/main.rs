//! The loopback editor. A sampler lives across requests; the Design and patch
//! draft are rebuilt from one posted form, never from server-side project state.

mod cfg;
mod page;
mod project;

use askama::Template;
use bindings::Fallback;
use cfg::Form;
use page::{Page, Preview, RouteGroup, RouteTarget, controls, source_display};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use tiny_http::{Header, Method, Request, Response, Server};
use wallpaper_bind::{BatteryState, Descriptions, Sampler, Samples, Source};
use wallpaper_studio_project::{bindings, effects, schema};

const STYLES: &str = include_str!("../assets/styles.css");
const HTMX: &str = include_str!("../assets/htmx.min.js");

// All windows served by this process share its lifetime, not a saved secret.
static TOKEN: LazyLock<String> = LazyLock::new(|| {
    let mut bytes = [0; 32];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .expect("session entropy");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
});

pub struct Reply {
    pub status: u16,
    pub headers: Vec<(&'static str, String)>,
    pub body: String,
}

impl Reply {
    fn new(status: u16, content_type: &str, body: String) -> Self {
        Reply {
            status,
            headers: vec![
                ("Content-Type", content_type.to_string()),
                // A live server can say this from the first response, so the
                // entry the ?<store-name> query key used to defeat is never
                // created.
                ("Cache-Control", "no-store".to_string()),
            ],
            body,
        }
    }

    fn html(body: String) -> Self {
        Reply::new(200, "text/html; charset=utf-8", body)
    }

    fn with(mut self, key: &'static str, value: &str) -> Self {
        self.headers.push((key, value.to_string()));
        self
    }
}

fn theme_of(cookie: Option<&str>) -> &'static str {
    let has = |want: &str| cookie.is_some_and(|c| c.split(';').any(|p| p.trim() == want));
    if has("theme=dark") {
        "dark"
    } else if has("theme=light") {
        "light"
    } else {
        // no cookie: the palette follows prefers-color-scheme, in CSS, because
        // nothing here can see it
        ""
    }
}

/// Resolution parsing is the module's, never re-derived here -- including its
/// edge cases: empty means 1080p, zero is rejected.
///
/// The emptiness check is strict rather than `.trim()`: collapsing whitespace
/// would fall back to the preset instead of letting parse_res reject it.
fn resolve(form: &Form) -> Result<(u32, u32), String> {
    let custom = cfg::get(form, "res-custom").unwrap_or("");
    let preset = cfg::get(form, "res").unwrap_or(bgsvg::params::RESOLUTIONS[0].0);
    let spec = if custom.is_empty() { preset } else { custom };
    let (w, h) = bgsvg::params::parse_res(spec).map_err(|e| e.to_string())?;
    bindings::validate_size([w, h])?;
    Ok((w, h))
}

fn render(form: &Form) -> Result<String, String> {
    let (w, h) = resolve(form)?;
    bgsvg::render_to_string(&cfg::build(form)?.to_string(), w, h).map_err(|e| e.to_string())
}

/// The page, optionally carrying a failed export independently of the preview.
fn page(form: Option<&Form>, theme: &'static str, export_error: String) -> Reply {
    Reply::html(
        view(form, theme, export_error)
            .render()
            .expect("the page template renders"),
    )
}

/// `page`'s view model, for the one reply that adds to it: a download says
/// where it was saved.
fn view(form: Option<&Form>, theme: &'static str, export_error: String) -> Page {
    let owned = Form::new();
    let f = form.unwrap_or(&owned);
    let (svg, error) = match render(f) {
        Ok(svg) => (svg, String::new()),
        // the page cannot be blank, so an unrenderable config still gets a
        // document -- with the reason in the banner
        Err(e) => (String::new(), e),
    };
    Page {
        token: &TOKEN,
        project_status: String::new(),
        patch: page::patch(f),
        theme,
        controls: controls(form),
        resolutions: &bgsvg::params::RESOLUTIONS,
        res: cfg::get(f, "res")
            .unwrap_or(bgsvg::params::RESOLUTIONS[0].0)
            .to_string(),
        res_custom: cfg::get(f, "res-custom").unwrap_or("").to_string(),
        error,
        export_error,
        saved: String::new(),
        svg,
        style: page::style(),
        moods: page::moods(form),
    }
}

/// Blank simulated inputs are unavailable, not zero or a live reading.
fn simulation(form: &Form) -> Result<Samples, String> {
    let number = |id: &str| -> Result<Option<f64>, String> {
        let Some(raw) = cfg::get(form, &format!("sim-{id}")).filter(|s| !s.is_empty()) else {
            return Ok(None);
        };
        let n = raw
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .ok_or_else(|| format!("{id}: expected a finite reading"))?;
        if matches!(id, "cpu" | "ram" | "gpu" | "battery" | "daylight")
            && !(0.0..=100.0).contains(&n)
            || matches!(id, "upload" | "download") && n < 0.
        {
            return Err(format!("{id}: reading outside source range"));
        }
        Ok(Some(n))
    };
    let state = match cfg::get(form, "sim-state").unwrap_or("ON_BATTERY") {
        "ON_BATTERY" => BatteryState::OnBattery,
        "PLUGGED" => BatteryState::Plugged,
        "NO_BATTERY" => BatteryState::NoBattery,
        _ => return Err("unexpected battery state".into()),
    };
    Ok(Samples {
        battery_state: Some(state),
        battery_charge: if state == BatteryState::NoBattery {
            None
        } else {
            number("battery")?
        },
        cpu: number("cpu")?,
        ram: number("ram")?,
        gpu: number("gpu")?,
        upload: number("upload")?,
        download: number("download")?,
        temperature: number("temperature")?,
        daylight: number("daylight")?,
    })
}

fn reading(n: Option<f64>, unit: &str) -> String {
    n.map(|n| {
        format!(
            "{}{unit}",
            format!("{n:.2}")
                .trim_end_matches('0')
                .trim_end_matches('.')
        )
    })
    .unwrap_or_else(|| "unavailable".into())
}

fn patch_preview(
    form: &Form,
    sampler: &mut Sampler,
    fragment: &mut Preview,
) -> Result<String, String> {
    let project = project::from_form(form)?;
    let [w, h] = project.size;
    let simulated = cfg::get(form, "mode") == Some("simulate");
    let samples = if simulated {
        simulation(form)?
    } else {
        sampler.sample()
    };
    let empty = Descriptions::default();
    let d = if simulated {
        &empty
    } else {
        &sampler.descriptions
    };
    for &source in page::SOURCES {
        let (id, label, unit) = source_display(source);
        let (value, device) = match source {
            Source::Cpu => (samples.cpu, None),
            Source::Ram => (samples.ram, None),
            Source::Gpu => (samples.gpu, d.gpu.as_ref()),
            Source::Battery => (samples.battery_charge, d.battery.as_ref()),
            Source::Upload => (samples.upload, d.interface.as_ref()),
            Source::Download => (samples.download, d.interface.as_ref()),
            Source::Temperature => (samples.temperature, d.temperature.as_ref()),
            Source::Daylight => (samples.daylight, None),
        };
        let mut text = reading(value, unit);
        if source == Source::Battery
            && let Some(state) = samples.battery_state
        {
            text.push_str(match state {
                BatteryState::NoBattery => " · NO_BATTERY",
                BatteryState::Plugged => " · PLUGGED",
                BatteryState::OnBattery => " · ON_BATTERY",
            });
        }
        if let Some(device) = device {
            text.push_str(&format!(" · {device}"));
        }
        fragment.connections.insert(
            id,
            RouteGroup {
                label,
                reading: text,
                targets: vec![],
            },
        );
    }
    let r = bindings::resolve(&project, &samples)?;
    for (path, result) in r.cables {
        let (key, _, _) = source_display(project.cables[&path].source);
        let value = match result.reason {
            Some(Fallback::Inactive) => "inactive branch · Design".into(),
            Some(Fallback::Unavailable) => "unavailable · Design".into(),
            Some(Fallback::NoEffect) => "inactive · no effect in this scene".into(),
            None => {
                let v = result.mapped.expect("a resolved mapping");
                let unit = if path.ends_with(".spin_rpm") {
                    " RPM"
                } else if path.ends_with(".bpm") {
                    " BPM"
                } else if path.ends_with(".angle") {
                    "°"
                } else {
                    ""
                };
                format!(
                    "{}{unit}",
                    v.as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| v.to_string())
                )
            }
        };
        fragment
            .connections
            .get_mut(key)
            .expect("every sampled source has a row")
            .targets
            .push(RouteTarget {
                path,
                value,
                inactive: matches!(result.reason, Some(Fallback::Inactive | Fallback::NoEffect)),
            });
    }
    bgsvg::render_to_string(&r.scene.to_string(), w, h).map_err(|e| e.to_string())
}

fn preview(form: &Form, sampler: &mut Sampler) -> Reply {
    let patch = cfg::get(form, "view") == Some("patch");
    let mut fragment = Preview {
        svg: String::new(),
        error: String::new(),
        connections: Default::default(),
        patch,
    };
    match if patch {
        patch_preview(form, sampler, &mut fragment)
    } else {
        render(form)
    } {
        Ok(svg) => fragment.svg = svg,
        Err(e) => fragment.error = e,
    }
    let reply = Reply::html(fragment.render().expect("preview renders"));
    if fragment.error.is_empty() {
        reply
    } else {
        reply.with("HX-Reswap", "none")
    }
}

/// Where a download goes: `$XDG_DOWNLOAD_DIR`, else `$HOME/Downloads`.
/// ponytail: the env var only, not `~/.config/user-dirs.dirs`; parse that file
/// if a localised folder (`~/Téléchargements`) ever has to be found unset.
fn downloads_dir(xdg: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    xdg.filter(|d| !d.as_os_str().is_empty())
        .or_else(|| home.map(|h| h.join("Downloads")))
}

/// Write `svg` into `dir` as `name`, creating `dir` if need be. A name already
/// taken becomes `name-2.svg`, `-3`, ...: the name carries no seed, so two
/// different wallpapers can share one, and an earlier save is never lost.
fn save(dir: &Path, name: &str, svg: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let stem = name.strip_suffix(".svg").unwrap_or(name);
    let (mut path, mut n) = (dir.join(name), 1);
    loop {
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut f) => return f.write_all(svg.as_bytes()).map(|()| path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                n += 1;
                path = dir.join(format!("{stem}-{n}.svg"));
            }
            Err(e) => return Err(e),
        }
    }
}

/// A native form submit, saved by the server rather than handed to the
/// browser. The window is surf, which displays any response WebKit can show
/// -- an SVG included -- whatever `Content-Disposition` says, and gives every
/// other download to `st` and curl as a fresh GET: an attachment response put
/// the render where the dock was and left no way back. The server only
/// listens on 127.0.0.1, so its downloads folder is the reader's own, and the
/// answer is the page again, saying where the file went.
///
/// The filename is the renderer's, not a copy of it: `lib.rs` builds the CLI's
/// output name the same way, from the same Scene (`{prefix}-{slug}-{w}x{h}`),
/// so a download lands beside CLI output with a matching name and cannot drift
/// from it.
fn download(form: &Form, theme: &'static str, dir: Option<PathBuf>) -> Reply {
    let json = match cfg::build(form) {
        Ok(design) => design.to_string(),
        Err(e) => return page(Some(form), theme, e),
    };
    let name = match (resolve(form), bgsvg::load(&json)) {
        (Ok((w, h)), Ok((_, scene))) => {
            format!("{}-{}-{w}x{h}.svg", scene.prefix(), scene.slug())
        }
        // whatever failed, the page carries the reason -- this used to throw
        // into the console and look like a dead button
        (Err(e), _) => return page(Some(form), theme, e),
        (_, Err(e)) => return page(Some(form), theme, e.to_string()),
    };
    let saved = render(form).and_then(|svg| {
        let dir = dir.ok_or("nowhere to save: neither XDG_DOWNLOAD_DIR nor HOME is set")?;
        save(&dir, &name, &svg)
            .map_err(|e| format!("could not save {name} in {}: {e}", dir.display()))
    });
    match saved {
        Ok(path) => {
            let mut v = view(Some(form), theme, String::new());
            v.saved = path.display().to_string();
            Reply::html(v.render().expect("the page template renders"))
        }
        Err(e) => page(Some(form), theme, e),
    }
}

fn project_page(form: Option<&Form>, theme: &'static str, message: String) -> Reply {
    let mut v = view(form, theme, String::new());
    v.project_status = message;
    Reply::html(v.render().expect("the page template renders"))
}

fn route(
    method: &Method,
    url: &str,
    body: &str,
    cookie: Option<&str>,
    sampler: &mut Sampler,
    active: Option<&Path>,
) -> Reply {
    // The window is opened on `/?<the build's store name>`, so that a WebKit
    // cache entry from an older build cannot answer for this one. That key
    // belongs to the cache and to nothing else: routing is on the path, or
    // every window nix run opens would be a 404.
    let path = url.split_once('?').map_or(url, |(p, _)| p);
    match (method, path) {
        (Method::Get, "/") => {
            let theme = theme_of(cookie);
            let Some(path) = active else {
                return page(None, theme, String::new());
            };
            let loaded = match project::load(path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    return page(None, theme, String::new());
                }
                result => result.map_err(|e| e.to_string()).and_then(|p| {
                    bindings::resolve(&p, &Samples::default())?;
                    project::editor_form(&p).map_err(|e| e.to_string())
                }),
            };
            match loaded {
                Ok(form) => page(Some(&form), theme, String::new()),
                Err(e) => project_page(None, theme, format!("Could not reopen saved project: {e}")),
            }
        }
        (Method::Post, "/save") => {
            let form = cfg::parse(body);
            let result = project::from_form(&form)
                .and_then(|p| project::save_project(active.ok_or("no config directory")?, &p));
            let message = match result {
                Ok(()) => "Project saved.".into(),
                Err(e) => format!("Not saved: {e}"),
            };
            project_page(Some(&form), theme_of(cookie), message)
        }
        (Method::Get, "/styles.css") => {
            Reply::new(200, "text/css; charset=utf-8", STYLES.to_string())
        }
        (Method::Get, "/playback.js") => Reply::new(
            200,
            "text/javascript; charset=utf-8",
            wallpaper_studio_project::PLAYBACK_JS.into(),
        ),
        (Method::Get, "/patch.js") => Reply::new(
            200,
            "text/javascript; charset=utf-8",
            include_str!("../assets/patch.js").into(),
        ),
        (Method::Get, "/htmx.min.js") => {
            Reply::new(200, "text/javascript; charset=utf-8", HTMX.to_string())
        }
        // Enter in a text field. The hidden default button in <header> sends
        // it here rather than to a theme button, so the gesture applies the
        // config -- which is all the live preview was doing anyway -- instead
        // of changing a palette nobody asked about.
        (Method::Post, "/") => page(Some(&cfg::parse(body)), theme_of(cookie), String::new()),
        (Method::Post, "/preview") => preview(&cfg::parse(body), sampler),
        (Method::Post, "/theme") => {
            let form = cfg::parse(body);
            // the button names the theme it produces, so this is normally a
            // direct read, not a guess at the opposite of the current one;
            // the flip is only a fallback for a POST from anywhere else
            let next = match cfg::get(&form, "theme") {
                Some("light") => "light",
                Some("dark") => "dark",
                _ if theme_of(cookie) == "dark" => "light",
                _ => "dark",
            };
            page(Some(&form), next, String::new()).with(
                "Set-Cookie",
                // a year, path-wide, not sent cross-site: it is a display
                // preference on a loopback server, nothing more
                &format!("theme={next}; Path=/; Max-Age=31536000; SameSite=Lax"),
            )
        }
        (Method::Post, "/download.svg") => {
            let var = |k| std::env::var_os(k).map(PathBuf::from);
            let dir = downloads_dir(var("XDG_DOWNLOAD_DIR"), var("HOME"));
            download(&cfg::parse(body), theme_of(cookie), dir)
        }
        _ => Reply::new(404, "text/plain; charset=utf-8", "not found".to_string()),
    }
}

fn main() -> std::io::Result<()> {
    let port = std::env::args()
        .skip_while(|a| a != "--port")
        .nth(1)
        .and_then(|p| p.parse::<u16>().ok())
        .unwrap_or(5173);
    let server = Server::http(("127.0.0.1", port))
        .unwrap_or_else(|e| panic!("wallpaper-studio-ui: cannot listen on 127.0.0.1:{port}: {e}"));
    let host = server.server_addr().to_string();
    eprintln!("wallpaper-studio-ui: http://{host}/");
    // ponytail: one request at a time. A second window would wait its turn;
    // the upgrade is tiny_http's own thread pool.
    let active = project::active_path();
    let mut sampler = Sampler::default();
    for request in server.incoming_requests() {
        serve(request, &mut sampler, &host, active.as_deref());
    }
    Ok(())
}

fn handle(
    request: &mut Request,
    sampler: &mut Sampler,
    host: &str,
    active: Option<&Path>,
) -> Reply {
    let header = |name: &'static str| {
        let mut values = request.headers().iter().filter(|h| h.field.equiv(name));
        let value = values.next()?.value.as_str();
        values.next().is_none().then_some(value)
    };
    let forbidden = || Reply::new(403, "text/plain", "request refused".into());
    // A browser omits the default HTTP port. Compare only to the bound
    // listener (with or without that exact suffix), never a client-supplied origin.
    let matches_listener =
        |authority: &str| authority == host || host.strip_suffix(":80") == Some(authority);
    if !header("Host").is_some_and(matches_listener) {
        return forbidden();
    }
    let cookie = header("Cookie").map(str::to_owned);
    let mut body = String::new();
    if request.method() == &Method::Post {
        if !header("Origin")
            .and_then(|o| o.strip_prefix("http://"))
            .is_some_and(matches_listener)
        {
            return forbidden();
        }
        if request
            .as_reader()
            .take(project::MAX_BYTES + 1)
            .read_to_string(&mut body)
            .is_err()
            || body.len() as u64 > project::MAX_BYTES
        {
            return Reply::new(400, "text/plain", "invalid or oversized form".into());
        }
        let token = form_urlencoded::parse(body.as_bytes()).find(|(k, _)| k == "token");
        if !token.is_some_and(|(_, v)| v == TOKEN.as_str()) {
            return forbidden();
        }
    }
    route(
        request.method(),
        request.url(),
        &body,
        cookie.as_deref(),
        sampler,
        active,
    )
}

fn serve(mut request: Request, sampler: &mut Sampler, host: &str, active: Option<&Path>) {
    let reply = handle(&mut request, sampler, host, active).with(
        "Content-Security-Policy",
        "frame-ancestors 'none'; form-action 'self'; base-uri 'none'",
    );
    let mut response = Response::from_string(reply.body).with_status_code(reply.status);
    for (k, v) in reply.headers {
        // add_header overwrites Content-Type rather than duplicating it, so
        // from_string's text/plain default is replaced, not appended to
        if let Ok(h) = Header::from_bytes(k.as_bytes(), v.as_bytes()) {
            response.add_header(h);
        }
    }
    request.respond(response).ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(method: &Method, url: &str, body: &str, cookie: Option<&str>) -> Reply {
        super::route(method, url, body, cookie, &mut Sampler::default(), None)
    }

    fn get(url: &str) -> Reply {
        route(&Method::Get, url, "", None)
    }

    #[test]
    fn save_requests_require_the_session_host_origin_and_token() {
        let token = format!("token={}", TOKEN.as_str()).leak();
        for (listener, host, origin) in [
            ("127.0.0.1:5173", "127.0.0.1:5173", "http://127.0.0.1:5173"),
            ("127.0.0.1:80", "127.0.0.1", "http://127.0.0.1"),
        ] {
            for (h, o, body, status) in [
                (host, origin, &*token, 200),
                ("other.invalid", origin, token, 403),
                (host, "http://other.invalid", token, 403),
                (host, "http://127.0.0.1:8080", token, 403),
                ("127.0.0.1:8080", origin, token, 403),
                (host, "", token, 403),
                (host, origin, "", 403),
                (host, origin, "token=wrong", 403),
            ] {
                let mut r = tiny_http::TestRequest::new()
                    .with_method(Method::Post)
                    .with_path("/save")
                    .with_body(body)
                    .with_header(Header::from_bytes("Host", h).unwrap());
                if !o.is_empty() {
                    r = r.with_header(Header::from_bytes("Origin", o).unwrap());
                }
                // A valid request reaches the save handler, without writing to the host.
                let reply = handle(&mut r.into(), &mut Sampler::default(), listener, None);
                assert_eq!(reply.status, status);
                if status == 200 {
                    assert!(reply.body.contains("Not saved: no config directory"));
                }
            }
        }
    }

    #[test]
    fn custom_size_limits_are_checked_before_rendering() {
        for size in ["1x1", "32768x512", "512x32768", "32768x32768"] {
            assert!(resolve(&cfg::parse(&format!("res-custom={size}"))).is_ok());
        }
        for size in ["1x65", "65x1", "32769x32768", "32768x32769", "1x4294967295"] {
            let body = format!("res-custom={size}");
            // Fail before trying any render if the shared guard is missing.
            assert!(resolve(&cfg::parse(&body)).is_err(), "{size}");
            let dir = tempfile::tempdir().unwrap();
            let active = dir.path().join("active.json");
            for path in ["/preview", "/save"] {
                let r = super::route(
                    &Method::Post,
                    path,
                    &body,
                    None,
                    &mut Sampler::default(),
                    Some(&active),
                );
                assert!(
                    r.body.contains("64:1") && !r.body.contains("<svg"),
                    "{path}"
                );
            }
            assert!(
                download(&cfg::parse(&body), "", Some(dir.path().into()))
                    .body
                    .contains("64:1")
            );
            assert!(names(dir.path()).is_empty());
        }
    }

    #[test]
    fn the_renderer_is_linked() {
        let svg = bgsvg::render_to_string("{}", 640, 360).expect("the empty config renders");
        assert!(
            svg.starts_with("<svg"),
            "expected an SVG document, got {:.40}",
            svg
        );
    }

    #[test]
    fn the_index_arrives_already_rendered() {
        let r = get("/");
        assert_eq!(r.status, 200);
        assert!(r.body.contains("<svg"), "the first paint carries a render");
        assert!(r.body.contains("id=\"cfg\""));
        assert!(
            r.body
                .contains("id=\"mood-blueprint\" name=\"mood\" value=\"blueprint\" checked")
        );
        assert!(
            r.headers
                .iter()
                .any(|(k, v)| *k == "Content-Type" && v.starts_with("text/html"))
        );
    }

    #[test]
    fn every_response_refuses_to_be_cached() {
        for url in ["/", "/styles.css", "/htmx.min.js", "/nope"] {
            let r = get(url);
            assert!(
                r.headers
                    .iter()
                    .any(|(k, v)| *k == "Cache-Control" && v == "no-store"),
                "{url} may be cached"
            );
        }
    }

    #[test]
    fn the_assets_are_served_from_the_binary() {
        let css = get("/styles.css");
        assert_eq!(css.status, 200);
        assert!(css.body.contains("#dock"));
        assert!(
            css.headers
                .iter()
                .any(|(k, v)| *k == "Content-Type" && v.starts_with("text/css"))
        );

        let js = get("/htmx.min.js");
        assert_eq!(js.status, 200);
        assert!(js.body.contains("htmx"));
    }

    #[test]
    fn the_cache_key_in_the_url_is_not_part_of_the_route() {
        // nix run hands surf `/?wallpaper-studio-ui-0.1.0`; matching on the
        // whole URL made that exact request a 404, which is a blank window
        let r = get("/?wallpaper-studio-ui-0.1.0");
        assert_eq!(r.status, 200);
        assert!(r.body.contains("<svg"), "the first paint carries a render");
        assert_eq!(get("/styles.css?anything").status, 200);
    }

    #[test]
    fn an_unknown_path_is_a_404() {
        assert_eq!(get("/nope").status, 404);
        assert_eq!(route(&Method::Post, "/nope", "", None).status, 404);
        // GET /theme is not a route either: only the method the button uses is
        assert_eq!(get("/theme").status, 404);
    }

    #[test]
    fn the_cookie_decides_the_theme_and_nothing_else_does() {
        assert_eq!(theme_of(None), "");
        assert_eq!(theme_of(Some("theme=dark")), "dark");
        assert_eq!(theme_of(Some("other=1; theme=light")), "light");
        assert_eq!(theme_of(Some("theme=purple")), "");
        assert!(
            get("/").body.contains("<html lang=\"en\">"),
            "no cookie means no attribute"
        );
        assert!(
            route(&Method::Get, "/", "", Some("theme=dark"))
                .body
                .contains("data-theme=\"dark\""),
        );
    }

    #[test]
    fn the_resolution_comes_from_the_module_not_from_here() {
        // an empty custom field falls back to the preset; the module decides
        // what each spelling means, including that "" is 1080p
        assert_eq!(
            resolve(&cfg::parse("res=1440p&res-custom=")),
            Ok((2560, 1440))
        );
        assert_eq!(
            resolve(&cfg::parse("res=1080p&res-custom=800x600")),
            Ok((800, 600))
        );
        assert!(resolve(&cfg::parse("res=1080p&res-custom=nonsense")).is_err());
    }

    fn post(url: &str, body: &str) -> Reply {
        route(&Method::Post, url, body, None)
    }

    /// What the browser posts with every control at its default.
    const DEFAULTS: &str = "seed=0&background=trihex&background.trihex.motion=STATIC\
&background.trihex.image=NONE&icon=hexatri&icon.hexatri.motion=ROTATE\
&overlay.matrix.angle=0\
&overlay.matrix.color=%23395e53&res=1080p&res-custom=";

    const PATCH_DESIGN: &str = "icon=punk&icon.punk.rider.spin_rpm=6";
    const PATCH: &str = r#"view=patch&mode=simulate&sim-cpu=50&cables={"icon.punk.rider.spin_rpm":{"source":"cpu","map":{"kind":"range","out":[2,24]}}}"#;

    #[test]
    fn saved_project_and_editor_preview_agree_for_a_fixed_snapshot() {
        for (source, sample) in [
            (
                "cpu",
                Samples {
                    cpu: Some(50.),
                    ..Samples::default()
                },
            ),
            (
                "daylight",
                Samples {
                    daylight: Some(50.),
                    ..Samples::default()
                },
            ),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("active.json");
            let patch = PATCH.replace("cpu", source);
            let body = format!("{PATCH_DESIGN}&{patch}&res-custom=640x360");
            let saved = super::route(
                &Method::Post,
                "/save",
                &body,
                None,
                &mut Sampler::default(),
                Some(&path),
            );
            assert!(saved.body.contains("Project saved."));
            let project_json = std::fs::read_to_string(&path).unwrap();
            assert!(!project_json.contains("sim-"));
            assert!(!project_json.contains("latitude"));
            assert!(!project_json.contains("longitude"));
            let mut frames = wallpaper_studio_project::Frames::new(
                wallpaper_studio_project::load_project(&path).unwrap(),
            );
            let svg = frames.step(&sample).unwrap().unwrap();
            let preview = post("/preview", &body);
            assert!(preview.body.contains("13 RPM"));
            let (preview_svg, _) = preview.body.split_once("<!--preview-status-->").unwrap();
            assert_eq!(preview_svg.trim(), svg.trim());
        }
        assert_eq!(
            get("/playback.js").body,
            wallpaper_studio_project::PLAYBACK_JS
        );
    }

    #[test]
    fn daylight_preview() {
        let patch = PATCH.replace("cpu", "daylight");
        let body = format!("{PATCH_DESIGN}&{patch}");
        assert!(post("/preview", &body).body.contains("Daylight · 50%"));
        assert!(simulation(&cfg::parse("sim-daylight=101")).is_err());
        assert_eq!(
            simulation(&cfg::parse("sim-daylight=")).unwrap().daylight,
            None
        );
    }

    #[test]
    fn patch_preview_resolves_a_simulated_cable_and_unplugs_to_design() {
        let connected = post("/preview", &format!("{PATCH_DESIGN}&{PATCH}"));
        assert!(connected.body.contains("CPU · 50%"));
        assert!(connected.body.contains("13 RPM"));
        let unplugged = post(
            "/preview",
            &format!("{PATCH_DESIGN}&view=patch&cables={{}}"),
        );
        assert!(
            unplugged
                .body
                .contains(&render(&cfg::parse(PATCH_DESIGN)).unwrap())
        );
        assert!(
            !connected
                .body
                .contains(&render(&cfg::parse(PATCH_DESIGN)).unwrap())
        );
    }

    #[test]
    fn patch_export_always_writes_the_design_render() {
        let dir = scratch("patch-export");
        let expected = render(&cfg::parse(PATCH_DESIGN)).unwrap();
        for extra in ["", PATCH] {
            download(
                &cfg::parse(&format!("{PATCH_DESIGN}&{extra}")),
                "",
                Some(dir.clone()),
            );
        }
        assert_eq!(names(&dir).len(), 2);
        for name in names(&dir) {
            assert_eq!(std::fs::read_to_string(dir.join(name)).unwrap(), expected);
        }
    }

    #[test]
    fn patch_theme_round_trip_retains_editor_state() {
        let r = post("/theme", &format!("{PATCH_DESIGN}&{PATCH}&theme=dark"));
        assert!(r.body.contains("value=\"patch\" checked"));
        assert!(r.body.contains("name=\"sim-cpu\" value=\"50\""));
        assert!(r.body.contains("name=\"cables\""));
        assert!(
            get("/patch.js")
                .headers
                .iter()
                .any(|(k, v)| *k == "Content-Type" && v.starts_with("text/javascript"))
        );
    }

    #[test]
    fn a_preview_is_an_svg_and_a_silent_banner() {
        let r = post("/preview", DEFAULTS);
        assert_eq!(r.status, 200);
        assert!(r.body.contains("<svg"));
        assert!(
            r.body
                .contains("id=\"error\" role=\"alert\" hx-swap-oob=\"true\" hidden")
        );
        assert!(!r.headers.iter().any(|(k, _)| *k == "HX-Reswap"));
    }

    #[test]
    fn a_rejected_config_keeps_the_last_render_on_screen() {
        // CLOSEOPEN with image NONE is reachable from the controls, and the
        // renderer rejects it
        let body = DEFAULTS.replace("motion=STATIC", "motion=CLOSEOPEN");
        let r = post("/preview", &body);
        assert_eq!(r.status, 200);
        assert!(
            r.headers
                .iter()
                .any(|(k, v)| *k == "HX-Reswap" && v == "none"),
            "without this htmx swaps the empty body in and #stage goes blank"
        );
        assert!(!r.body.contains("<svg"), "nothing may replace the render");
        assert!(
            r.body.contains("CLOSEOPEN"),
            "the renderer's own words: {}",
            r.body
        );
        assert!(!r.body.contains(" hidden"), "the banner has to be visible");
    }

    #[test]
    fn an_out_of_range_spin_keeps_the_last_render() {
        // 31 is one over the renderer's limit and reachable by typing
        let body = DEFAULTS.replace("icon=hexatri", "icon=punk") + "&icon.punk.rider.spin_rpm=31";
        let r = post("/preview", &body);
        assert!(
            r.headers
                .iter()
                .any(|(k, v)| *k == "HX-Reswap" && v == "none")
        );
        assert!(!r.body.contains("<svg"), "nothing may replace the render");
        assert!(r.body.contains("icon.punk.rider.spin_rpm"), "{}", r.body);
    }

    #[test]
    fn a_bad_resolution_reaches_the_same_banner() {
        let body = DEFAULTS.replace("res-custom=", "res-custom=1920x0");
        let r = post("/preview", &body);
        assert!(
            r.headers
                .iter()
                .any(|(k, v)| *k == "HX-Reswap" && v == "none")
        );
        assert!(!r.body.contains(" hidden"));
    }

    #[test]
    fn the_preview_follows_the_selected_output_ratio() {
        let tall = post(
            "/preview",
            &DEFAULTS.replace("res-custom=", "res-custom=1080x1920"),
        );
        assert!(tall.body.contains("width=\"1080\""), "{:.200}", tall.body);
        assert!(tall.body.contains("height=\"1920\""), "{:.200}", tall.body);
    }

    #[test]
    fn pressing_enter_applies_the_config_and_leaves_the_theme_alone() {
        // the reflex gesture in Custom size, the only free-text field there
        // is. The theme buttons are form-owned and would otherwise be first in
        // tree order, so this used to flip the palette and persist a cookie.
        let body = DEFAULTS.replace("motion=STATIC", "motion=SCAN");
        let r = route(&Method::Post, "/", &body, Some("theme=dark"));
        assert_eq!(r.status, 200);
        assert!(r.body.contains("<svg"), "Enter re-renders");
        assert!(
            r.body.contains("value=\"SCAN\" checked"),
            "the posted config comes back intact"
        );
        assert!(r.body.contains("data-theme=\"dark\""), "the theme in force");
        assert!(
            !r.headers.iter().any(|(k, _)| *k == "Set-Cookie"),
            "Enter is not a theme press"
        );
    }

    #[test]
    fn toggling_the_theme_sets_the_cookie_and_keeps_the_config() {
        // the Light button: visible under a light palette, posts the
        // target it goes to, not a flip of the current one
        let body = format!(
            "{}&theme=dark",
            DEFAULTS.replace("motion=STATIC", "motion=SCAN")
        );
        let r = route(&Method::Post, "/theme", &body, None);
        assert_eq!(r.status, 200);
        assert!(
            r.headers
                .iter()
                .any(|(k, v)| *k == "Cache-Control" && v == "no-store")
        );
        let cookie = r
            .headers
            .iter()
            .find(|(k, _)| *k == "Set-Cookie")
            .expect("a cookie");
        assert!(cookie.1.starts_with("theme=dark;"), "{}", cookie.1);
        assert!(cookie.1.contains("SameSite=Lax"), "{}", cookie.1);
        assert!(r.body.contains("data-theme=\"dark\""));
        // the posted config survives the round trip
        assert!(
            r.body.contains("value=\"SCAN\" checked"),
            "the choice is kept"
        );
        assert!(r.body.contains("<svg"), "and it is re-rendered");
    }

    #[test]
    fn toggling_again_goes_back() {
        // the Void button, visible while the cookie reads dark, posts light
        let body = format!("{DEFAULTS}&theme=light");
        let r = route(&Method::Post, "/theme", &body, Some("theme=dark"));
        assert!(
            r.headers
                .iter()
                .any(|(k, v)| *k == "Set-Cookie" && v.starts_with("theme=light;")),
        );
        assert!(r.body.contains("data-theme=\"light\""));
    }

    #[test]
    fn the_first_press_under_a_dark_os_goes_to_light_in_one_step() {
        // no cookie: CSS shows the Void button under a dark OS, and Void
        // posts theme=light. The old flip -- theme_of(None) == "" so "not
        // dark" -> always go to dark -- would have sent this reader further
        // into the palette they were already looking at instead of out of it.
        let body = format!("{DEFAULTS}&theme=light");
        let r = route(&Method::Post, "/theme", &body, None);
        assert!(
            r.headers
                .iter()
                .any(|(k, v)| *k == "Set-Cookie" && v.starts_with("theme=light;")),
        );
        assert!(r.body.contains("data-theme=\"light\""));
    }

    /// A fresh, empty directory of this test's own under the system temp dir,
    /// so no test writes into the reader's real downloads folder.
    fn scratch(test: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("wsui-{}-{test}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    /// The files a directory holds, by name, sorted.
    fn names(dir: &std::path::Path) -> Vec<String> {
        let mut out: Vec<String> = std::fs::read_dir(dir)
            .map(|d| {
                d.map(|e| e.unwrap().file_name().into_string().unwrap())
                    .collect()
            })
            .unwrap_or_default();
        out.sort();
        out
    }

    #[test]
    fn a_download_is_saved_under_the_name_the_cli_gives_it() {
        let dir = scratch("cli-name");
        let r = download(&cfg::parse(DEFAULTS), "", Some(dir.clone()));
        // bgsvg's own lib.rs writes {prefix}-{slug}-{w}x{h}.svg
        let name = "trihex-static-rotate-hexatri-none-none-1920x1080.svg";
        assert_eq!(names(&dir), [name]);
        let saved = std::fs::read_to_string(dir.join(name)).unwrap();
        assert!(saved.starts_with("<svg"), "{saved:.40}");
        // the answer is the page, not the file: surf would display an SVG
        // response however it was marked, and leave the reader stuck in it
        assert!(
            r.headers
                .iter()
                .any(|(k, v)| *k == "Content-Type" && v.starts_with("text/html"))
        );
        assert!(!r.headers.iter().any(|(k, _)| *k == "Content-Disposition"));
        let shown = format!("Saved to {}", dir.join(name).display());
        assert!(r.body.contains(&shown), "the page says where: {}", r.body);
        assert!(r.body.contains("<svg"), "and the render stays on stage");
    }

    #[test]
    fn the_download_name_follows_the_config() {
        let dir = scratch("follows");
        let body = DEFAULTS
            .replace("icon=hexatri", "icon=ship")
            .replace("image=NONE", "image=STARFIELD")
            .replace("res-custom=", "res-custom=800x600");
        download(&cfg::parse(&body), "", Some(dir.clone()));
        // background.trihex.motion stays STATIC, and a ship's foreground reads
        // "static" too -- the slug is fully determined, not a guess
        assert_eq!(
            names(&dir),
            ["trihex-static-static-ship-space-none-800x600.svg"]
        );
    }

    #[test]
    fn a_zine_download_is_named_zine() {
        let dir = scratch("zine");
        let body = DEFAULTS.replace("background=trihex", "background=summit");
        download(&cfg::parse(&body), "", Some(dir.clone()));
        assert_eq!(
            names(&dir),
            ["zine-summit-flurry-rotate-hexatri-none-1920x1080.svg"]
        );
    }

    #[test]
    fn a_download_of_a_rejected_config_saves_nothing_and_says_why() {
        let dir = scratch("rejected");
        let body = DEFAULTS.replace("motion=STATIC", "motion=CLOSEOPEN");
        let r = download(&cfg::parse(&body), "", Some(dir.clone()));
        assert!(names(&dir).is_empty(), "nothing written");
        assert!(r.body.contains("CLOSEOPEN"), "the reason is on the page");
        assert!(!r.body.contains("Saved to"));
    }

    #[test]
    fn a_second_save_never_overwrites_the_first() {
        // the name carries no seed, so two different wallpapers can share it
        let dir = scratch("twice");
        let first = save(&dir, "a.svg", "<svg>1</svg>").unwrap();
        let second = save(&dir, "a.svg", "<svg>2</svg>").unwrap();
        assert_eq!(first, dir.join("a.svg"));
        assert_eq!(second, dir.join("a-2.svg"));
        assert_eq!(std::fs::read_to_string(first).unwrap(), "<svg>1</svg>");
        assert_eq!(std::fs::read_to_string(second).unwrap(), "<svg>2</svg>");
    }

    #[test]
    fn patch_save_failure_is_separate_from_preview_errors() {
        // a file where the directory should be
        let dir = scratch("blocked");
        std::fs::write(&dir, "").unwrap();
        let form = cfg::parse(&format!("{DEFAULTS}&view=patch"));
        let r = download(&form, "", Some(dir.clone()));
        assert!(
            r.body
                .contains("id=\"export-error\" role=\"alert\">could not save")
        );
        assert!(r.body.contains("id=\"error\" role=\"alert\" hidden"));
        assert!(
            !preview(&form, &mut Sampler::default())
                .body
                .contains("export-error")
        );
        std::fs::remove_file(&dir).unwrap();
    }

    #[test]
    fn no_downloads_folder_reaches_the_banner() {
        let r = download(&cfg::parse(DEFAULTS), "", None);
        assert!(r.body.contains("nowhere to save"), "{}", r.body);
        assert!(!r.body.contains("Saved to"));
    }

    #[test]
    fn the_downloads_folder_is_xdg_s_else_home_downloads() {
        assert_eq!(
            downloads_dir(Some("/x/dl".into()), Some("/home/a".into())),
            Some("/x/dl".into())
        );
        assert_eq!(
            downloads_dir(None, Some("/home/a".into())),
            Some("/home/a/Downloads".into())
        );
        assert_eq!(downloads_dir(None, None), None);
    }

    #[test]
    fn a_theme_press_keeps_the_open_mood_tab() {
        let body = format!("{DEFAULTS}&mood=zine&theme=dark");
        let r = route(&Method::Post, "/theme", &body, None);
        assert!(
            r.body
                .contains("id=\"mood-zine\" name=\"mood\" value=\"zine\" checked")
        );
        assert!(
            r.body
                .contains("id=\"mood-blueprint\" name=\"mood\" value=\"blueprint\">")
        );
    }
}
