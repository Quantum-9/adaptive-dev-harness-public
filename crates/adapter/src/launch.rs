use crate::{Result, Task};

fn is_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._:/@-".contains(c))
}

pub(crate) fn check(task: &Task, session: Option<&str>) -> Result<()> {
    if task.prompt.trim().is_empty() {
        return Err("empty prompt".into());
    }
    if task.instructions.trim().is_empty() || task.instructions.contains('\0') {
        return Err("invalid role text".into());
    }
    if !is_name(task.model) {
        return Err("invalid model name".into());
    }
    if session.is_some_and(|name| !is_name(name)) {
        return Err("invalid session name".into());
    }
    Ok(())
}
