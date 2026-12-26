#[cfg(windows)]
mod engine {
    use rusqlite::{Connection, OpenFlags};
    use std::fs::{self, File, OpenOptions};
    use std::io::{self, Write};
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};

    const TASK: &str = "offline acceptance task";

    fn root() -> io::Result<PathBuf> {
        let exe = std::env::current_exe()?;
        let root = exe
            .parent()
            .filter(|p| p.ends_with("bin"))
            .and_then(Path::parent)
            .filter(|p| p.ends_with("positive"))
            .ok_or_else(|| io::Error::other("wrong inert location"))?;
        Ok(root.to_path_buf())
    }

    fn inspect(db: &Path) -> Result<String, Box<dyn std::error::Error>> {
        let conn = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        conn.busy_timeout(Duration::from_secs(2))?;
        let row = conn.query_row(
            "SELECT state,task,(SELECT reason FROM attempt_observations WHERE id=attempts.id) FROM attempts WHERE id='offline-m0'",
            [],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, Option<String>>(2)?)),
        )?;
        let count: i64 = conn.query_row("SELECT count(*) FROM attempts", [], |r| r.get(0))?;
        if row.1 != TASK || count != 1 {
            return Err(io::Error::other("wrong durable task/row count").into());
        }
        Ok(format!("{}:{}", row.0, row.2.as_deref().unwrap_or("-")))
    }

    fn hold(path: &Path) -> io::Result<File> {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .open(path)
    }

    pub fn run() -> Result<(), Box<dyn std::error::Error>> {
        let mut args = std::env::args_os().skip(1);
        let root = root()?;
        let db = root.join("attempts.sqlite3");
        let now = Instant::now();
        match (args.next().as_deref(), args.next()) {
            (Some(arg), None) if arg == "--m0-fixture-self-check" => {
                writeln!(io::stdout().lock(), "m0-fake-engine:self-check:ok")?;
            }
            (Some(arg), None) if arg == "--m0-observe-durable-state" => {
                writeln!(io::stdout().lock(), "{}", inspect(&db)?)?;
            }
            (Some(arg), None) if arg == "--m0-inert-descendant" => {
                let _descendant = hold(&root.join("child.lock"))?;
                fs::write(root.join("child.ready"), b"inert")?;
                while now.elapsed() < Duration::from_secs(40) {
                    thread::sleep(Duration::from_millis(100));
                }
            }
            (Some(arg), None) if arg == TASK => {
                let mut count = OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(root.join("entries"))?;
                count.write_all(b"entered\n")?;
                count.sync_all()?;
                if inspect(&db)? != "claimed:-" {
                    return Err(io::Error::other("no durable claim at launch").into());
                }
                let _own = hold(&root.join("parent.lock"))?;
                let mut child = Command::new(std::env::current_exe()?)
                    .arg("--m0-inert-descendant")
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()?;
                fs::write(root.join("parent.ready"), b"durable claim observed")?;
                while now.elapsed() < Duration::from_secs(40) {
                    if child.try_wait()?.is_some() {
                        break;
                    }
                    thread::sleep(Duration::from_millis(100));
                }
            }
            _ => return Err(io::Error::other("expected one inert test argument").into()),
        }
        Ok(())
    }
}

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    engine::run()
}

#[cfg(not(windows))]
fn main() -> std::io::Result<()> {
    Err(std::io::Error::other(
        "the inert engine runs only on Windows",
    ))
}
