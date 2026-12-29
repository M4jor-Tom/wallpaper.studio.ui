//! The loopback editor. Design and simulated patch are rebuilt from one form.

mod bindings;
mod cfg;
mod effects;
mod mapping;
mod page;
mod path;
mod project;
mod reactive;
mod schema;

use askama::Template;
use bindings::Fallback;
use cfg::Form;
use mapping::{BatteryState, Samples, Source};
use page::{Page, Preview, RouteGroup, RouteTarget, controls, source_display};
use std::fs;
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use tempfile::NamedTempFile;
use tiny_http::{Header, Method, Request, Response, Server};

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
                // Prevent new cache entries. The store-name query bypasses older ones.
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
    let preset = cfg::get(form, "res").unwrap_or(wallpaper_studio_svg::params::RESOLUTIONS[0].0);
    let spec = if custom.is_empty() { preset } else { custom };
    let (w, h) = wallpaper_studio_svg::params::parse_res(spec).map_err(|e| e.to_string())?;
    bindings::validate_size([w, h])?;
    Ok((w, h))
}

fn render(form: &Form) -> Result<String, String> {
    let (w, h) = resolve(form)?;
    wallpaper_studio_svg::render_to_string(&cfg::build(form)?.to_string(), w, h)
        .map_err(|e| e.to_string())
}

/// The page, optionally carrying a failed export independently of the preview.
fn page(form: Option<&Form>, theme: &'static str, export_error: String) -> Reply {
    Reply::html(
        view(form, theme, export_error)
            .render()
            .expect("the page template renders"),
    )
}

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
        draft: String::new(),
        // Never reopen the same invalid draft in a loop or overwrite a posted edit.
        reopen: form.is_none() && export_error.is_empty(),
        patch: page::patch(f),
        theme,
        controls: controls(form),
        resolutions: &wallpaper_studio_svg::params::RESOLUTIONS,
        res: cfg::get(f, "res")
            .unwrap_or(wallpaper_studio_svg::params::RESOLUTIONS[0].0)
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

fn patch_preview(form: &Form, fragment: &mut Preview) -> Result<String, String> {
    let cables = project::cables(form)?;
    let simulation = simulation(form);
    let unavailable = Samples::default();
    let samples = simulation.as_ref().unwrap_or(&unavailable);
    for &source in page::SOURCES {
        let (id, label, unit) = source_display(source);
        let mut text = reading(samples.reading(source), unit);
        if source == Source::Battery
            && let Some(state) = samples.battery_state
        {
            text.push_str(match state {
                BatteryState::NoBattery => " · NO_BATTERY",
                BatteryState::Plugged => " · PLUGGED",
                BatteryState::OnBattery => " · ON_BATTERY",
            });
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
    // Build the chart from the posted cables, even if this very edit breaks the preview.
    for (path, cable) in &cables {
        let (key, _, _) = source_display(cable.source);
        fragment
            .connections
            .get_mut(key)
            .expect("every sampled source has a row")
            .targets
            .push(RouteTarget {
                path: path.clone(),
                value: "preview failed".into(),
                inactive: false,
            });
    }
    let project = project::with_cables(form, cables)?;
    let [w, h] = project.size;
    let r = bindings::resolve(&project, &simulation?)?;
    for target in fragment
        .connections
        .values_mut()
        .flat_map(|group| &mut group.targets)
    {
        let path = &target.path;
        let result = &r.cables[path];
        target.inactive = matches!(result.reason, Some(Fallback::Inactive | Fallback::NoEffect));
        target.value = match result.reason {
            Some(Fallback::Inactive) => "inactive branch · Design".into(),
            Some(Fallback::Unavailable) => "unavailable · Design".into(),
            Some(Fallback::NoEffect) => "inactive · no effect in this scene".into(),
            None => {
                let v = result.mapped.as_ref().expect("a resolved mapping");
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
    }
    wallpaper_studio_svg::render_to_string(&r.scene.to_string(), w, h).map_err(|e| e.to_string())
}

fn preview(form: &Form) -> Reply {
    let patch = cfg::get(form, "view") == Some("patch");
    let mut fragment = Preview {
        svg: String::new(),
        error: String::new(),
        connections: Default::default(),
    };
    match if patch {
        patch_preview(form, &mut fragment)
    } else {
        render(form)
    } {
        Ok(svg) => fragment.svg = svg,
        Err(e) => fragment.error = e,
    }
    Reply::html(fragment.render().expect("preview renders"))
}

/// Where a download goes: `$XDG_DOWNLOAD_DIR`, else `$HOME/Downloads`.
/// ponytail: the env var only, not `~/.config/user-dirs.dirs`; parse that file
/// if a localised folder (`~/Téléchargements`) ever has to be found unset.
fn downloads_dir(xdg: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    xdg.filter(|d| !d.as_os_str().is_empty())
        .or_else(|| home.map(|h| h.join("Downloads")))
}

fn stage(dir: &Path, text: &str) -> io::Result<NamedTempFile> {
    fs::create_dir_all(dir)?;
    let mut file = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o666))
        .tempfile_in(dir)?;
    file.write_all(text.as_bytes())?;
    Ok(file)
}

/// The name carries no seed, so two different wallpapers can share one.
fn save(dir: &Path, name: &str, svg: &str) -> io::Result<PathBuf> {
    let (stem, suffix) = name.split_once('.').expect("generated SVG filename");
    let mut file = stage(dir, svg)?;
    let (mut path, mut n) = (dir.join(name), 1);
    loop {
        match file.persist_noclobber(&path) {
            Ok(_) => return Ok(path),
            Err(e) if e.error.kind() == ErrorKind::AlreadyExists => {
                file = e.file;
                n += 1;
                path = dir.join(format!("{stem}-{n}.{suffix}"));
            }
            Err(e) => return Err(e.error),
        }
    }
}

fn occupied(path: &Path) -> io::Result<bool> {
    match path.symlink_metadata() {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn publish_pair(
    svg: NamedTempFile,
    json: NamedTempFile,
    art: &Path,
    side: &Path,
) -> io::Result<()> {
    // The selectable SVG only becomes visible once its mapping is in place.
    let held = json.persist_noclobber(side)?;
    if let Err(e) = svg.persist_noclobber(art) {
        rollback_mapping(&held, side)?;
        return Err(e.error);
    }
    Ok(())
}

fn rollback_mapping(held: &fs::File, side: &Path) -> io::Result<()> {
    let ours = held.metadata()?;
    let current = side.symlink_metadata()?;
    if (ours.dev(), ours.ino()) == (current.dev(), current.ino()) {
        fs::remove_file(side)?;
    }
    Ok(())
}

fn save_pair(dir: &Path, stem: &str, svg: &str, mapping: &str) -> io::Result<(PathBuf, PathBuf)> {
    let mut n = 0;
    loop {
        n += 1;
        let name = if n == 1 {
            stem.to_owned()
        } else {
            format!("{stem}-{n}")
        };
        let art = dir.join(format!("{name}.reactive.svg"));
        let side = art.with_extension("json");
        if occupied(&art)? || occupied(&side)? {
            continue;
        }
        match publish_pair(stage(dir, svg)?, stage(dir, mapping)?, &art, &side) {
            Ok(()) => return Ok((art, side)),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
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
fn export(form: &Form, theme: &'static str, dir: Option<PathBuf>, reactive: bool) -> Reply {
    let publish = || -> Result<String, String> {
        let (w, h) = resolve(form)?;
        let design = cfg::build(form)?;
        let (_, scene) =
            wallpaper_studio_svg::load(&design.to_string()).map_err(|e| e.to_string())?;
        let stem = format!("{}-{}-{w}x{h}", scene.prefix(), scene.slug());
        let dir = dir.ok_or("nowhere to save: neither XDG_DOWNLOAD_DIR nor HOME is set")?;
        let saved = if reactive {
            // Identical Designs can use switch_0 for unrelated effects. Give each
            // exported artwork its own publication directory, even without a mapping.
            let mut bytes = [0; 16];
            fs::File::open("/dev/urandom")
                .and_then(|mut file| file.read_exact(&mut bytes))
                .map_err(|e| format!("could not generate artwork ID: {e}"))?;
            let id = format!("studio_{:032x}", u128::from_be_bytes(bytes));
            let (svg, mapping) = reactive::render(&project::from_form(form)?, &id)?;
            save_pair(&dir, &stem, &svg, &mapping)
                .map(|(art, side)| format!("{} and {}", art.display(), side.display()))
        } else {
            let svg = wallpaper_studio_svg::svg::build_svg(w, h, &scene);
            save(&dir, &format!("{stem}.svg"), &svg).map(|path| path.display().to_string())
        };
        saved.map_err(|e| format!("could not save {stem} in {}: {e}", dir.display()))
    };
    match publish() {
        Ok(saved) => {
            let mut v = view(Some(form), theme, String::new());
            v.saved = saved;
            Reply::html(v.render().expect("the page template renders"))
        }
        Err(e) => page(Some(form), theme, e),
    }
}

fn route(method: &Method, url: &str, body: &str, cookie: Option<&str>) -> Reply {
    // The window is opened on `/?<the build's store name>`, so that a WebKit
    // cache entry from an older build cannot answer for this one. That key
    // belongs to the cache and to nothing else: routing is on the path, or
    // every window nix run opens would be a 404.
    let path = url.split_once('?').map_or(url, |(p, _)| p);
    match (method, path) {
        (Method::Get, "/") => page(None, theme_of(cookie), String::new()),
        (Method::Post, "/open") => {
            let theme = theme_of(cookie);
            let form = cfg::parse(body);
            let opened = project::open(cfg::get(&form, "draft").unwrap_or(""));
            if cfg::get(&form, "validate") == Some("1") {
                return Reply::new(
                    200,
                    "text/plain; charset=utf-8",
                    opened.err().unwrap_or_default(),
                );
            }
            match opened {
                Ok(form) => page(Some(&form), theme, String::new()),
                Err(e) => page(None, theme, format!("Could not open draft: {e}")),
            }
        }
        (Method::Post, "/draft") => {
            let form = cfg::parse(body);
            let mut v = view(Some(&form), theme_of(cookie), String::new());
            match project::draft(&form) {
                Ok(json) => v.draft = json,
                Err(e) => v.export_error = format!("Not saved: {e}"),
            }
            Reply::html(v.render().expect("the page template renders"))
        }
        (Method::Get, "/styles.css") => {
            Reply::new(200, "text/css; charset=utf-8", STYLES.to_string())
        }
        (Method::Get, "/playback.js") => Reply::new(
            200,
            "text/javascript; charset=utf-8",
            include_str!("../assets/playback.js").into(),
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
        (Method::Post, "/preview") => preview(&cfg::parse(body)),
        (Method::Post, "/theme") => {
            let form = cfg::parse(body);
            let next = match cfg::get(&form, "theme") {
                Some("light") => "light",
                Some("dark") => "dark",
                _ => return Reply::new(400, "text/plain", "invalid theme".into()),
            };
            page(Some(&form), next, String::new()).with(
                "Set-Cookie",
                // a year, path-wide, not sent cross-site: it is a display
                // preference on a loopback server, nothing more
                &format!("theme={next}; Path=/; Max-Age=31536000; SameSite=Lax"),
            )
        }
        (Method::Post, "/download.svg" | "/download.reactive.svg") => {
            let var = |k| std::env::var_os(k).map(PathBuf::from);
            let dir = downloads_dir(var("XDG_DOWNLOAD_DIR"), var("HOME"));
            export(
                &cfg::parse(body),
                theme_of(cookie),
                dir,
                path == "/download.reactive.svg",
            )
        }
        _ => Reply::new(404, "text/plain; charset=utf-8", "not found".to_string()),
    }
}

fn parse_port(args: &[std::ffi::OsString]) -> std::io::Result<u16> {
    match args {
        [] => Some(5173),
        [flag, port] if flag == "--port" => port.to_str().and_then(|s| s.parse().ok()),
        _ => None,
    }
    .ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "usage: wallpaper-studio-ui [--port 0-65535]",
        )
    })
}

fn main() -> std::io::Result<()> {
    let port = parse_port(&std::env::args_os().skip(1).collect::<Vec<_>>())?;
    let server = Server::http(("127.0.0.1", port))
        .unwrap_or_else(|e| panic!("wallpaper-studio-ui: cannot listen on 127.0.0.1:{port}: {e}"));
    let host = server.server_addr().to_string();
    eprintln!("wallpaper-studio-ui: http://{host}/");
    // ponytail: one request at a time. A second window would wait its turn;
    // the upgrade is tiny_http's own thread pool.
    for request in server.incoming_requests() {
        serve(request, &host);
    }
    Ok(())
}

fn handle(request: &mut Request, host: &str) -> Reply {
    let header = |name: &'static str| {
        let mut values = request.headers().iter().filter(|h| h.field.equiv(name));
        let value = values.next()?.value.as_str();
        values.next().is_none().then_some(value)
    };
    let forbidden = || Reply::new(403, "text/plain", "request refused".into());
    // Accept only loopback names on the bound port. A browser omits :80.
    let Some(authority) = header("Host") else {
        return forbidden();
    };
    let local = host.replace("127.0.0.1", "localhost");
    let matches = |listener: &str, value: &str| {
        listener == value || listener.strip_suffix(":80") == Some(value)
    };
    let Some(listener) = [host, &local].into_iter().find(|h| matches(h, authority)) else {
        return forbidden();
    };
    let cookie = header("Cookie").map(str::to_owned);
    let mut body = String::new();
    if request.method() == &Method::Post {
        if !header("Origin")
            .and_then(|o| o.strip_prefix("http://"))
            .is_some_and(|origin| matches(listener, origin))
        {
            return forbidden();
        }
        // Drafts and cables can triple when form-encoded. Allow room for
        // the other controls too; project::open and draft bound decoded JSON.
        let limit = 3 * project::MAX_BYTES + 64 * 1024;
        if request
            .as_reader()
            .take(limit as u64 + 1)
            .read_to_string(&mut body)
            .is_err()
            || body.len() > limit
        {
            return Reply::new(400, "text/plain", "invalid or oversized form".into());
        }
        let token = form_urlencoded::parse(body.as_bytes()).find(|(k, _)| k == "token");
        if !token.is_some_and(|(_, v)| v == TOKEN.as_str()) {
            return forbidden();
        }
    }
    route(request.method(), request.url(), &body, cookie.as_deref())
}

fn serve(mut request: Request, host: &str) {
    let reply = handle(&mut request, host).with(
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

    fn download(form: &Form, theme: &'static str, dir: Option<PathBuf>) -> Reply {
        export(form, theme, dir, false)
    }

    fn get(url: &str) -> Reply {
        route(&Method::Get, url, "", None)
    }

    #[test]
    fn studio_keeps_drafts_in_the_browser() {
        let page = get("/").body;
        assert!(page.contains("Export Reactive SVG"));
        assert!(!page.contains("Save project"));
        assert_eq!(post("/save", "").status, 404);
        assert!(!page.contains("value=\"live\""));
        let draft = post("/draft", &format!("{PATCH_DESIGN}&{PATCH}"));
        assert!(draft.body.contains("id=\"draft-status\""));
    }

    #[test]
    fn port_defaults_only_when_omitted() {
        let port = |args: &[&str]| parse_port(&args.iter().map(Into::into).collect::<Vec<_>>());
        assert_eq!(port(&[]).unwrap(), 5173);
        for n in [0, 5174, 65535] {
            assert_eq!(port(&["--port", &n.to_string()]).unwrap(), n);
        }
        for args in [
            vec!["--port"],
            vec!["--port", "abc"],
            vec!["--port", "65536"],
            vec!["--other", "123"],
        ] {
            assert!(port(&args).is_err());
        }
    }

    #[test]
    fn save_requests_require_the_session_host_origin_and_token() {
        let token = format!("token={}", TOKEN.as_str()).leak();
        for (listener, host, origin) in [
            ("127.0.0.1:5173", "127.0.0.1:5173", "http://127.0.0.1:5173"),
            ("127.0.0.1:80", "127.0.0.1", "http://127.0.0.1"),
            ("127.0.0.1:5173", "localhost:5173", "http://localhost:5173"),
            ("127.0.0.1:80", "localhost", "http://localhost"),
            ("127.0.0.1:80", "localhost:80", "http://localhost:80"),
            ("127.0.0.1:80", "127.0.0.1:80", "http://127.0.0.1"),
            ("127.0.0.1:80", "127.0.0.1", "http://127.0.0.1:80"),
            ("127.0.0.1:80", "localhost:80", "http://localhost"),
            ("127.0.0.1:80", "localhost", "http://localhost:80"),
        ] {
            for (h, o, body, status) in [
                (host, origin, &*token, 200),
                ("other.invalid", origin, token, 403),
                (host, "http://other.invalid", token, 403),
                (host, "http://127.0.0.1:8080", token, 403),
                (host, "http://localhost:8080", token, 403),
                (host, "http://localhost:80:80", token, 403),
                ("localhost:80:80", origin, token, 403),
                ("localhost:5173:80", "http://localhost:5173:80", token, 403),
                ("localhost:5173", "http://localhost:5173:80", token, 403),
                ("localhost:8080", "http://localhost:8080", token, 403),
                ("localhost:5173", "http://127.0.0.1:5173", token, 403),
                ("127.0.0.1:5173", "http://localhost:5173", token, 403),
                (
                    "localhost.evil:5173",
                    "http://localhost.evil:5173",
                    token,
                    403,
                ),
                ("localhost", "http://127.0.0.1", token, 403),
                ("127.0.0.1:8080", origin, token, 403),
                (host, "", token, 403),
                (host, origin, "", 403),
                (host, origin, "token=wrong", 403),
            ] {
                let mut r = tiny_http::TestRequest::new()
                    .with_method(Method::Post)
                    .with_path("/draft")
                    .with_body(body)
                    .with_header(Header::from_bytes("Host", h).unwrap());
                if !o.is_empty() {
                    r = r.with_header(Header::from_bytes("Origin", o).unwrap());
                }
                let reply = handle(&mut r.into(), listener);
                assert_eq!(reply.status, status);
                if status == 200 {
                    assert!(reply.body.contains("data-draft=\"{"));
                }
            }
        }
    }

    #[test]
    fn get_requires_a_loopback_host_on_the_bound_port() {
        let get = |host: &str| {
            let request = tiny_http::TestRequest::new()
                .with_path("/styles.css")
                .with_header(Header::from_bytes("Host", host).unwrap());
            handle(&mut request.into(), "127.0.0.1:5173").status
        };
        assert_eq!(get("localhost:5173"), 200);
        assert_eq!(get("127.0.0.1:5173"), 200);
        for host in [
            "localhost",
            "127.0.0.1",
            "127.0.0.1:80",
            "localhost:5174",
            "other:5173",
        ] {
            assert_eq!(get(host), 403, "{host}");
        }
        assert_eq!(
            handle(&mut tiny_http::TestRequest::new().into(), "127.0.0.1:5173").status,
            403
        );
    }

    #[test]
    fn localhost_does_not_bypass_unique_headers_or_body_limit() {
        let token = format!("token={}", TOKEN.as_str()).leak();
        let request = || {
            tiny_http::TestRequest::new()
                .with_method(Method::Post)
                .with_path("/draft")
                .with_header(Header::from_bytes("Host", "localhost:5173").unwrap())
                .with_header(Header::from_bytes("Origin", "http://localhost:5173").unwrap())
        };
        for (name, value) in [
            ("Host", "localhost:5173"),
            ("Origin", "http://localhost:5173"),
        ] {
            let r = request()
                .with_header(Header::from_bytes(name, value).unwrap())
                .with_body(token);
            assert_eq!(handle(&mut r.into(), "127.0.0.1:5173").status, 403);
        }
        let oversized =
            format!("{token}&{}", "x".repeat(3 * project::MAX_BYTES + 64 * 1024)).leak();
        assert_eq!(
            handle(&mut request().with_body(oversized).into(), "127.0.0.1:5173").status,
            400
        );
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
            for path in ["/preview", "/draft"] {
                let r = post(path, &body);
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
    fn studio_does_not_link_playback_or_sampling() {
        let lock = include_str!("../Cargo.lock");
        for package in [
            "wallpaper-bind",
            "wallpaper-studio-project",
            "wallpaper-play",
        ] {
            assert!(
                !lock.contains(&format!("name = \"{package}\"")),
                "unexpected dependency: {package}"
            );
        }
    }

    #[test]
    fn the_renderer_is_linked() {
        let svg = wallpaper_studio_svg::render_to_string("{}", 640, 360)
            .expect("the empty config renders");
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
    const PATCH: &str = r#"view=patch&sim-cpu=50&cables={"icon.punk.rider.spin_rpm":{"source":"cpu","map":{"kind":"range","out":[2,24]}}}"#;

    #[test]
    fn draft_reopens_with_design_fallback_not_simulated_speed() {
        let body = format!("{PATCH_DESIGN}&{PATCH}");
        let json = project::draft(&cfg::parse(&body)).unwrap();
        let mut form = project::open(&json).unwrap();
        form.push(("view".into(), "patch".into()));
        let reopened = preview(&form);
        assert!(reopened.body.contains("unavailable · Design"));
        assert!(
            reopened
                .body
                .contains(&render(&cfg::parse(PATCH_DESIGN)).unwrap())
        );
    }

    #[test]
    fn daylight_preview() {
        let patch = PATCH.replace("cpu", "daylight");
        let body = format!("{PATCH_DESIGN}&{patch}");
        assert!(post("/preview", &body).body.contains("Daylight · 50%"));
        for value in ["101", "NaN", "inf"] {
            assert!(simulation(&cfg::parse(&format!("sim-daylight={value}"))).is_err());
        }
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
    fn failed_patch_preview_keeps_the_posted_routes_editable() {
        let body = r#"view=patch&sim-cpu=50&cables={"background.trihex.motion":{"source":"cpu","map":{"kind":"threshold","stops":[{"at":0,"value":"CLOSEOPEN"}]}},"seed":{"source":"ram","map":{"kind":"range","out":[0,3]}}}"#;
        for (extra, error) in [
            ("", "CLOSEOPEN"),
            ("&sim-ram=101", "outside source range"),
            ("&res-custom=1x65", "64:1"),
        ] {
            let reply = post("/preview", &format!("{body}{extra}"));
            assert!(reply.body.trim_start().starts_with("<!--preview-status-->"));
            assert!(reply.body.contains(error), "{error}");
            for path in ["background.trihex.motion", "seed"] {
                assert!(
                    reply
                        .body
                        .contains(&format!(r#"id="route-{path}" data-route="{path}">"#)),
                    "{path}: {error}"
                );
            }
        }
    }

    #[test]
    fn reactive_exports_preserve_suffix_and_never_bake_readings() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("art&ink");
        let forms = ["50", "90"]
            .map(|reading| cfg::parse(&format!("{PATCH_DESIGN}&{}", PATCH.replace("50", reading))));
        let compile =
            |form| reactive::render(&project::from_form(form).unwrap(), "studio_test").unwrap();
        assert_eq!(compile(&forms[0]), compile(&forms[1]));
        let replies = forms.map(|form| export(&form, "", Some(dir.clone()), true).body);
        let files = names(&dir);
        assert_eq!(files.len(), 4);
        let mut pairs = Vec::new();
        for name in files.iter().filter(|n| n.ends_with(".reactive.svg")) {
            let art = dir.join(name);
            let side = art.with_extension("json");
            let saved = format!(
                r#"id="saved" role="status">Saved to {} and {}</p>"#,
                art.display(),
                side.display()
            )
            .replace('&', "&#38;");
            assert!(replies.iter().any(|body| body.contains(&saved)));
            pairs.push((
                fs::read_to_string(art).unwrap(),
                fs::read_to_string(side).unwrap(),
            ));
        }
        assert_eq!(pairs.len(), 2);
        assert_eq!(pairs[0].1, pairs[1].1);
        let (svg, mapping) = &pairs[0];
        assert!(svg.contains("var(--rpm,6)"));
        assert!(!svg.contains("sim-cpu") && !svg.contains("<script") && !svg.contains("cables"));
        let wire: serde_json::Value = serde_json::from_str(mapping).unwrap();
        assert_eq!(
            wire,
            serde_json::json!({"version":1,"mappings":{"rpm":{"source":"cpu","map":{"kind":"range","out":[2.,24.]}}}})
        );
    }

    #[test]
    fn unrelated_switches_dont_share_a_publication_directory() {
        let identity = |target: &str| {
            let tmp = tempfile::tempdir().unwrap();
            let dir = tmp.path();
            let body = r#"icon=punk&cables={"icon.punk.chatter":{"source":"cpu","map":{"kind":"threshold","stops":[{"at":0,"value":false},{"at":0.5,"value":true}]}}}"#;
            let form = cfg::parse(&body.replace("chatter", target));
            export(&form, "", Some(dir.into()), true);
            let name = names(dir)
                .into_iter()
                .find(|n| n.ends_with(".reactive.svg"))
                .unwrap();
            let svg = fs::read_to_string(dir.join(name)).unwrap();
            assert!(svg.contains("var(--switch_0,"));
            let id = svg.split_once("urn:wallpaper:studio_").unwrap().1;
            id.split_once(":signals:1").unwrap().0.to_owned()
        };
        let first = identity("chatter");
        assert_ne!(first, identity("crest_wave"));
        assert_ne!(first, identity("chatter"));
    }

    #[test]
    fn invalid_or_unrepresentable_exports_leave_no_file() {
        let dir = tempfile::tempdir().unwrap();
        for cables in [
            "{}",
            r#"{"seed":{"source":"ram","map":{"kind":"range","out":[0,4294967295]}}}"#,
            r#"{"icon.park.pompom":{"source":"cpu","map":{"kind":"threshold","stops":[{"at":0,"value":true}]}}}"#,
            r#"{"background.trihex.motion":{"source":"cpu","map":{"kind":"threshold","stops":[{"at":0,"value":"CLOSEOPEN"}]}}}"#,
        ] {
            let form = cfg::parse(&format!("cables={cables}"));
            let reply = export(&form, "", Some(dir.path().into()), true);
            assert!(reply.body.contains("id=\"export-error\""), "{cables}");
            assert!(names(dir.path()).is_empty());
        }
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
    }

    #[test]
    fn a_rejected_config_keeps_the_last_render_on_screen() {
        // CLOSEOPEN with image NONE is reachable from the controls, and the
        // renderer rejects it
        let body = DEFAULTS.replace("motion=STATIC", "motion=CLOSEOPEN");
        let r = post("/preview", &body);
        assert_eq!(r.status, 200);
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
        assert!(!r.body.contains("<svg"), "nothing may replace the render");
        assert!(r.body.contains("icon.punk.rider.spin_rpm"), "{}", r.body);
    }

    #[test]
    fn a_bad_resolution_reaches_the_same_banner() {
        let body = DEFAULTS.replace("res-custom=", "res-custom=1920x0");
        let r = post("/preview", &body);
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
    fn malformed_theme_posts_do_not_set_a_cookie() {
        for body in ["", "theme=unknown"] {
            let reply = post("/theme", body);
            assert_eq!(reply.status, 400);
            assert!(!reply.headers.iter().any(|(k, _)| *k == "Set-Cookie"));
        }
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
        // wallpaper-studio-svg's own lib.rs writes {prefix}-{slug}-{w}x{h}.svg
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
    fn exports_use_the_same_umask_as_an_ordinary_file() {
        let dir = tempfile::tempdir().unwrap();
        let ordinary = dir.path().join("ordinary");
        std::fs::write(&ordinary, "").unwrap();
        let exported = save(dir.path(), "a.svg", "<svg/>").unwrap();
        let (art, side) = save_pair(dir.path(), "a", "<svg/>", "{}").unwrap();
        let expected = ordinary.metadata().unwrap().permissions();
        for path in [exported, art, side] {
            assert_eq!(path.metadata().unwrap().permissions(), expected);
        }
    }

    #[test]
    fn paired_names() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        std::fs::write(dir.join("art.reactive.svg"), "old svg").unwrap();
        std::fs::write(dir.join("art-2.reactive.json"), "old json").unwrap();
        let (a, b) = save_pair(dir, "art", "drawing", "wiring").unwrap();
        assert_eq!(a, dir.join("art-3.reactive.svg"));
        assert_eq!(b, a.with_extension("json"));
        assert_eq!(std::fs::read_to_string(a).unwrap(), "drawing");
        assert_eq!(std::fs::read_to_string(b).unwrap(), "wiring");
        assert!(!dir.join("art.reactive.json").exists());
        assert!(!dir.join("art-2.reactive.svg").exists());
        assert_eq!(
            std::fs::read_to_string(dir.join("art.reactive.svg")).unwrap(),
            "old svg"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("art-2.reactive.json")).unwrap(),
            "old json"
        );
    }

    #[test]
    fn save_pair_skips_dangling_links() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        for name in ["art.reactive.json", "art-2.reactive.svg"] {
            std::os::unix::fs::symlink("missing", dir.join(name)).unwrap();
            assert!(occupied(&dir.join(name)).unwrap());
        }
        let (art, _) = save_pair(dir, "art", "drawing", "wiring").unwrap();
        assert_eq!(art, dir.join("art-3.reactive.svg"));
    }

    #[test]
    fn save_pair_cannot_publish_over_a_competing_mapping() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let art = dir.join("art.reactive.svg");
        let side = art.with_extension("json");
        let svg = stage(dir, "drawing").unwrap();
        let json = stage(dir, "mapping").unwrap();
        fs::write(&side, "sentinel").unwrap();
        let err = publish_pair(svg, json, &art, &side).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(side).unwrap(), "sentinel");
        assert!(!art.exists());
    }

    #[test]
    fn save_pair_rolls_back_json_when_svg_is_taken() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let old = dir.join("blocked.reactive.svg");
        let side = old.with_extension("json");
        fs::write(&old, "sentinel").unwrap();
        let err = publish_pair(
            stage(dir, "new").unwrap(),
            stage(dir, "{}").unwrap(),
            &old,
            &side,
        )
        .unwrap_err();
        assert_eq!(err.kind(), ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(old).unwrap(), "sentinel");
        assert!(!side.exists());
    }

    #[test]
    fn save_pair_rollback_leaves_replacement_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let side = tmp.path().join("art.reactive.json");
        let held = fs::File::create(&side).unwrap();
        fs::remove_file(&side).unwrap();
        fs::write(&side, "replacement").unwrap();
        rollback_mapping(&held, &side).unwrap();
        assert_eq!(fs::read_to_string(side).unwrap(), "replacement");
    }

    #[test]
    fn save_pair_rollback_propagates_metadata_errors() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("file");
        let held = fs::File::create(&file).unwrap();
        let err = rollback_mapping(&held, &file.join("art.reactive.json")).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::NotADirectory);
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
        assert_eq!(
            occupied(&dir.join("art.reactive.svg")).unwrap_err().kind(),
            ErrorKind::NotADirectory
        );
        let form = cfg::parse(&format!("{DEFAULTS}&view=patch"));
        let r = download(&form, "", Some(dir.clone()));
        assert!(
            r.body
                .contains("id=\"export-error\" role=\"alert\">could not save")
        );
        assert!(r.body.contains("id=\"error\" role=\"alert\" hidden"));
        assert!(!preview(&form).body.contains("export-error"));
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
