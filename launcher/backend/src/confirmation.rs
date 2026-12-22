//! Only new explicit Steam state events confirm a launch, never CLI exit status.
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub(crate) struct SteamLog {
    path: PathBuf,
    identity: Option<(u64, u64)>,
    offset: u64,
    partial: Vec<u8>,
    skip_partial: bool,
    anchor: Vec<u8>,
}

impl SteamLog {
    pub(crate) fn snapshot(path: &Path) -> io::Result<Self> {
        let mut result = Self {
            path: path.to_owned(),
            identity: None,
            offset: 0,
            partial: Vec::new(),
            skip_partial: false,
            anchor: Vec::new(),
        };
        match File::open(path) {
            Ok(mut file) => {
                let metadata = file.metadata()?;
                result.identity = Some((metadata.dev(), metadata.ino()));
                result.offset = metadata.len();
                result.anchor = anchor(&mut file, result.offset)?;
                if result.offset > 0 {
                    file.seek(SeekFrom::End(-1))?;
                    let mut byte = [0];
                    file.read_exact(&mut byte)?;
                    result.skip_partial = byte[0] != b'\n';
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        Ok(result)
    }

    pub(crate) fn poll(&mut self, appid: u32) -> io::Result<Option<bool>> {
        Ok(self.events(appid)?.last().copied())
    }

    pub(crate) fn events(&mut self, appid: u32) -> io::Result<Vec<bool>> {
        let mut file = match File::open(&self.path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let metadata = file.metadata()?;
        let identity = (metadata.dev(), metadata.ino());
        if self.identity.is_some_and(|previous| previous != identity)
            || metadata.len() < self.offset
            || (!self.anchor.is_empty() && anchor(&mut file, self.offset)? != self.anchor)
        {
            // A replacement may contain historical events. Start at its end, never confirm from them.
            self.offset = metadata.len();
            self.partial.clear();
            self.skip_partial = false;
            if self.offset > 0 {
                file.seek(SeekFrom::End(-1))?;
                let mut byte = [0];
                file.read_exact(&mut byte)?;
                self.skip_partial = byte[0] != b'\n';
            }
        }
        self.identity = Some(identity);
        file.seek(SeekFrom::Start(self.offset))?;
        let mut bytes = Vec::new();
        (&mut file).take(256 * 1024).read_to_end(&mut bytes)?;
        self.offset += bytes.len() as u64;
        self.anchor = anchor(&mut file, self.offset)?;
        let mut events = Vec::new();
        for byte in bytes {
            if byte == b'\n' {
                if !self.skip_partial {
                    if let Some(state) = state_event(&String::from_utf8_lossy(&self.partial), appid)
                    {
                        events.push(state);
                    }
                }
                self.partial.clear();
                self.skip_partial = false;
            } else if !self.skip_partial {
                if self.partial.len() < 16 * 1024 {
                    self.partial.push(byte);
                } else {
                    self.partial.clear();
                    self.skip_partial = true;
                }
            }
        }
        Ok(events)
    }
}

fn anchor(file: &mut File, offset: u64) -> io::Result<Vec<u8>> {
    let length = offset.min(64);
    file.seek(SeekFrom::Start(offset - length))?;
    let mut bytes = vec![0; length as usize];
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn state_event(line: &str, appid: u32) -> Option<bool> {
    // Match the whole AppID and explicit state list; "Starting app", PID tracking and Update Running are insufficient.
    let (_, event) = line.split_once("] AppID ")?;
    let (id, states) = event.split_once(" state changed : ")?;
    if id != appid.to_string() {
        return None;
    }
    Some(states.split(',').any(|state| state.trim() == "App Running"))
}

pub(crate) fn wait_for_running(
    mut log: SteamLog,
    appid: u32,
    timeout: Duration,
    mut check_client: impl FnMut() -> io::Result<()>,
) -> io::Result<bool> {
    let start = Instant::now();
    loop {
        check_client()?;
        if log.poll(appid)? == Some(true) {
            return Ok(true);
        }
        if start.elapsed() >= timeout {
            return Ok(false);
        }
        std::thread::sleep(Duration::from_millis(200).min(timeout.saturating_sub(start.elapsed())));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, io::Write};

    fn fixture() -> tempfile::TempDir {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/test-fixtures");
        fs::create_dir_all(&path).unwrap();
        tempfile::tempdir_in(path).unwrap()
    }
    fn append(path: &Path, text: &str) {
        File::options()
            .create(true)
            .append(true)
            .open(path)
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
    }
    const RUNNING: &str =
        "[2026-12-18 12:00:00] AppID 42 state changed : Fully Installed,App Running,\n";

    #[test]
    fn old_records_other_appids_and_non_running_events_never_confirm() {
        let temp = fixture();
        let path = temp.path().join("content_log.txt");
        append(&path, RUNNING);
        let mut log = SteamLog::snapshot(&path).unwrap();
        assert_eq!(log.poll(42).unwrap(), None);
        append(
            &path,
            "[date] AppID 420 state changed : Fully Installed,App Running,\n[date] Starting app 42\n[date] AppID 42 update changed : Running,\n",
        );
        assert_eq!(log.poll(42).unwrap(), None);
        append(&path, "[date] AppID 42 state changed : Fully Installed,\n");
        assert_eq!(log.poll(42).unwrap(), Some(false));
        append(&path, RUNNING);
        assert_eq!(log.poll(42).unwrap(), Some(true));
    }

    #[test]
    fn partial_lines_rotation_and_quick_exit_do_not_create_false_success() {
        let temp = fixture();
        let path = temp.path().join("content_log.txt");
        append(&path, "[date] AppID 42 state changed : Fully Installed,");
        let mut log = SteamLog::snapshot(&path).unwrap();
        append(&path, "App Running,\n");
        assert_eq!(log.poll(42).unwrap(), None);
        append(
            &path,
            "[date] AppID 42 state changed : Fully Installed,App Run",
        );
        assert_eq!(log.poll(42).unwrap(), None);
        append(
            &path,
            "ning,\n[date] AppID 42 state changed : Fully Installed,\n",
        );
        assert_eq!(log.poll(42).unwrap(), Some(false));
        fs::rename(&path, temp.path().join("old.txt")).unwrap();
        append(&path, RUNNING);
        assert_eq!(log.poll(42).unwrap(), None);
        // The rotation boundary is discarded conservatively; the next complete fresh record confirms.
        append(&path, "\n");
        append(&path, RUNNING);
        assert_eq!(log.poll(42).unwrap(), Some(true));
    }

    #[test]
    fn command_success_without_a_steam_event_times_out_unconfirmed() {
        let temp = fixture();
        let path = temp.path().join("content_log.txt");
        let log = SteamLog::snapshot(&path).unwrap();
        assert!(!wait_for_running(log, 42, Duration::ZERO, || Ok(())).unwrap());
        let log = SteamLog::snapshot(&path).unwrap();
        append(&path, RUNNING);
        assert!(wait_for_running(log, 42, Duration::ZERO, || Ok(())).unwrap());
    }

    #[test]
    fn rewritten_log_with_same_inode_and_larger_size_is_not_fresh_confirmation() {
        let temp = fixture();
        let path = temp.path().join("content_log.txt");
        append(&path, "old unrelated log content\n");
        let mut log = SteamLog::snapshot(&path).unwrap();
        fs::write(
            &path,
            format!("{}{}", "rewritten history\n".repeat(10), RUNNING),
        )
        .unwrap();
        assert_eq!(log.poll(42).unwrap(), None);
        append(&path, RUNNING);
        assert_eq!(log.poll(42).unwrap(), Some(true));
    }
}
