use super::Worktree;
use crate::lifecycle::Lifecycle;
use std::path::Path;

pub(crate) fn unsealed(path: &Path, base: &str, revision: &str, run: &Lifecycle) -> Worktree {
    Worktree {
        lifecycle: run.clone(),
        path: path.to_path_buf(),
        revision: revision.to_owned(),
        base_revision: base.to_owned(),
        capture: None,
        witness: None,
    }
}
