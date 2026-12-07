use crate::bindings::{self, Project, Samples};
use serde_json::Value;

/// One saved project, independent of subsequent file edits.
pub struct Frames {
    project: Project,
    previous: Option<Value>,
}

impl Frames {
    pub fn new(project: Project) -> Self {
        Self {
            project,
            previous: None,
        }
    }

    pub fn is_reactive(&self) -> bool {
        !self.project.cables.is_empty()
    }

    pub fn step(&mut self, samples: &Samples) -> Result<Option<String>, String> {
        let scene = bindings::resolve(&self.project, samples)?.scene;
        if self.previous.as_ref() == Some(&scene) {
            return Ok(None);
        }
        let [w, h] = self.project.size;
        let svg = bgsvg::render_to_string(&scene.to_string(), w, h).map_err(|e| e.to_string())?;
        self.previous = Some(scene);
        Ok(Some(svg))
    }
}
