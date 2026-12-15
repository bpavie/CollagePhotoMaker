//! Undo/redo with whole-project snapshots. Slider drags within one second are merged
//! into a single step, as in PIC.

use std::time::{Duration, Instant};

use crate::model::CollageProject;

const HISTORY_LIMIT: usize = 100;
const BURST: Duration = Duration::from_millis(1000);

#[derive(Default)]
pub struct History {
    undo: Vec<CollageProject>,
    redo: Vec<CollageProject>,
    last_burst: Option<(&'static str, Instant)>,
}

impl History {
    /// Remember `before` as an undo step. Changes with the same `burst` key that follow
    /// each other within a second share one step.
    pub fn record(&mut self, before: &CollageProject, burst: Option<&'static str>) {
        let now = Instant::now();
        if let (Some(key), Some((last, at))) = (burst, self.last_burst) {
            if key == last && now.duration_since(at) < BURST {
                self.last_burst = Some((key, now));
                return;
            }
        }
        self.undo.push(before.clone());
        if self.undo.len() > HISTORY_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.last_burst = burst.map(|k| (k, now));
    }

    pub fn undo(&mut self, current: &CollageProject) -> Option<CollageProject> {
        let previous = self.undo.pop()?;
        self.redo.push(current.clone());
        self.last_burst = None;
        Some(previous)
    }

    pub fn redo(&mut self, current: &CollageProject) -> Option<CollageProject> {
        let next = self.redo.pop()?;
        self.undo.push(current.clone());
        self.last_burst = None;
        Some(next)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}
