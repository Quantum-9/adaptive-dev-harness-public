use std::fs;
use std::io;

fn vanished(error: &io::Error) -> bool {
    const NO_PROCESS: i32 = 3;
    error.kind() == io::ErrorKind::NotFound || error.raw_os_error() == Some(NO_PROCESS)
}

pub(super) fn live(group: i32) -> io::Result<bool> {
    for entry in fs::read_dir("/proc")? {
        let entry = entry?;
        if entry
            .file_name()
            .to_str()
            .and_then(|s| s.parse::<u32>().ok())
            .is_none()
        {
            continue;
        }
        let status = match fs::read(entry.path().join("stat")) {
            Ok(value) => value,
            Err(error) if vanished(&error) => continue,
            Err(error) => return Err(error),
        };
        let end = status
            .iter()
            .rposition(|byte| *byte == b')')
            .ok_or_else(|| io::Error::other("malformed process status"))?;
        let rest = status
            .get(end.saturating_add(1)..)
            .ok_or_else(|| io::Error::other("missing process state"))?;
        let mut fields = rest
            .split(u8::is_ascii_whitespace)
            .filter(|field| !field.is_empty());
        let state = fields
            .next()
            .ok_or_else(|| io::Error::other("missing process state"))?;
        let id = fields
            .nth(1)
            .and_then(|f| std::str::from_utf8(f).ok())
            .and_then(|f| f.parse::<i32>().ok());
        if id == Some(group) && !matches!(state, b"Z" | b"X" | b"x") {
            return Ok(true);
        }
    }
    Ok(false)
}
