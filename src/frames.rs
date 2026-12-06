//! One long-lived sampler, independent of the editor. Only frames go to stdout.
use crate::bindings::{self, Project, Samples};
use crate::{desktop, signals::Sampler};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::io::{self, Write};
use std::path::Path;

#[derive(Default)]
struct Frames {
    previous: Option<(serde_json::Value, [u32; 2])>,
    error: Option<String>,
}

impl Frames {
    fn step(&mut self, p: &Project, samples: &Samples) -> Result<Option<String>, String> {
        let resolved = (bindings::resolve(p, samples)?.scene, p.size);
        if self.previous.as_ref() == Some(&resolved) {
            return Ok(None);
        }
        let [w, h] = p.size;
        let svg =
            bgsvg::render_to_string(&resolved.0.to_string(), w, h).map_err(|e| e.to_string())?;
        self.previous = Some(resolved);
        Ok(Some(svg))
    }

    fn emit(
        &mut self,
        result: Result<Option<String>, String>,
        mut out: impl Write,
        mut diagnostics: impl Write,
    ) -> io::Result<()> {
        match result {
            Ok(frame) => {
                self.error = None;
                if let Some(svg) = frame {
                    serde_json::to_writer(&mut out, &serde_json::json!({"svg":svg}))?;
                    out.write_all(b"\n")?;
                    out.flush()?;
                }
            }
            Err(e) if self.error.as_ref() != Some(&e) => {
                writeln!(diagnostics, "wallpaper-studio-ui --frames: {e}")?;
                self.error = Some(e);
            }
            Err(_) => (),
        }
        Ok(())
    }
}

pub fn run(path: &Path) -> io::Result<()> {
    let mut frames = Frames::default();
    let mut sampler = Sampler::default();
    let stdout = io::stdout();
    let mut out = stdout.lock();
    let timeout = Timespec {
        tv_sec: 1,
        tv_nsec: 0,
    };
    loop {
        // Opening by path sees an atomic replacement, never a partial save.
        let result = desktop::load(path)
            .map_err(|e| format!("{}: {e}", path.display()))
            .and_then(|p| frames.step(&p, &sampler.sample()));
        if let Err(e) = frames.emit(result, &mut out, io::stderr().lock()) {
            return if e.kind() == io::ErrorKind::BrokenPipe {
                Ok(())
            } else {
                Err(e)
            };
        }
        // With a static scene we may never write again. Wait for the next
        // sample OR a disconnected consumer, without sending heartbeats.
        let mut fds = [PollFd::new(&stdout, PollFlags::empty())];
        match poll(&mut fds, Some(&timeout)) {
            Ok(0) | Err(rustix::io::Errno::INTR) => (),
            Ok(_) => return Ok(()),
            Err(e) => return Err(e.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn frames_write_only_changed_successful_renders() {
        let mut p: Project = serde_json::from_value(json!({"version":1,"design":{"icon":{"punk":{}}},"size":[640,360],"cables":{"icon.punk.rider.spin_rpm":{"source":"cpu","map":{"kind":"range","out":[6,18]}}}})).unwrap();
        let mut frames = Frames::default();
        let mut bytes = vec![];
        let mut errors = vec![];
        for (cpu, version) in [(0., 1), (0., 1), (50., 1), (50., 2), (50., 2), (100., 1)] {
            p.version = version;
            let samples = Samples {
                cpu: Some(cpu),
                ..Samples::default()
            };
            let result = frames.step(&p, &samples);
            frames.emit(result, &mut bytes, &mut errors).unwrap();
        }
        assert_eq!(String::from_utf8(errors).unwrap().lines().count(), 1);
        let ndjson = String::from_utf8(bytes).unwrap();
        let records: Vec<Value> = ndjson
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(records.len(), 3);
        for (record, rpm) in records.iter().zip([6, 12, 18]) {
            let design = json!({"icon":{"punk":{"rider":{"spin_rpm":rpm}}}});
            assert_eq!(
                record["svg"],
                bgsvg::render_to_string(&design.to_string(), 640, 360).unwrap()
            );
        }
        for size in [[32769, 32769], [65, 1], [1, 65]] {
            p.size = size;
            assert!(frames.step(&p, &Samples::default()).is_err());
        }
        p.size = [640, 360];
        let samples = Samples {
            cpu: Some(100.),
            ..Samples::default()
        };
        assert!(
            frames.step(&p, &samples).unwrap().is_none(),
            "error did not invalidate last good"
        );
        p.size = [800, 600];
        assert!(
            frames.step(&p, &samples).unwrap().is_some(),
            "size changes are frames"
        );
    }
}
