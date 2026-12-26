//! The copies and moves rustyfiles runs now, for the Files tab. rustyfiles tells its add-ons nothing about them, but it keeps a journal of
//! each (`%APPDATA%\\rustyfiles\\jobs\\*.jrn`, for going on after a crash): the plan with every file's size, then a line per finished file.
//! It is only read here. The layout is no promise of rustyfiles': what is not understood shows nothing.
//!
//! A line is `crc<TAB>kind<TAB>fields`: `B` c|m rename verify dest sources, `J` op replace size src dst, `P` the plan is whole, `F` index.

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

const FILE_SHARE_READ: u32 = 1;
const FILE_SHARE_ALL: u32 = 7;
/// At most this much of a journal at once: one of a hundred thousand files is read over a few looks.
const STEP: u64 = 8 << 20;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Journal {
    /// How far the file was read.
    at: u64,
    /// The start of a line whose end is not there yet.
    rest: Vec<u8>,
    pub moves: bool,
    /// On one volume: it is over at once.
    pub renames: bool,
    pub dest: PathBuf,
    sizes: Vec<u64>,
    total: u64,
    done: u64,
    planned: bool,
}

impl Journal {
    fn take(&mut self, bytes: &[u8]) {
        self.at += bytes.len() as u64;
        self.rest.extend_from_slice(bytes);
        let Some(end) = self.rest.iter().rposition(|b| *b == b'\n') else { return };
        let left = self.rest.split_off(end + 1);
        let whole = std::mem::replace(&mut self.rest, left);
        for line in String::from_utf8_lossy(&whole).lines() {
            self.line(line);
        }
    }

    fn line(&mut self, line: &str) {
        let f: Vec<&str> = line.split('\t').skip(1).collect();
        match f[..] {
            ["B", kind, rename, _, dest, ..] => {
                self.moves = kind == "m";
                self.renames = rename == "1";
                self.dest = PathBuf::from(dest);
            }
            ["J", _, _, size, ..] => {
                let size = size.parse().unwrap_or(0);
                self.sizes.push(size);
                self.total += size;
            }
            ["P"] => self.planned = true,
            ["F", index] => {
                if let Some(size) = index.parse::<usize>().ok().and_then(|i| self.sizes.get_mut(i)) {
                    self.done += std::mem::take(size);
                }
            }
            _ => {}
        }
    }

    /// None: not to be known (the plan is not whole, or it is one file, which is said only when it is over).
    pub fn percent(&self) -> Option<u32> {
        (self.planned && self.sizes.len() > 1 && self.total > 0).then(|| (self.done as f64 / self.total as f64 * 100.0) as u32)
    }

    /// Whether there is something to show.
    pub fn shows(&self) -> bool {
        self.planned && !self.renames && !self.sizes.is_empty()
    }
}

/// Another process writes it: the job runs. (One cut off lies there until rustyfiles asks about it.)
fn written_now(path: &Path) -> bool {
    OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(path).is_err() && path.exists()
}

/// Goes on reading `path`, letting its writer do anything meanwhile.
fn read_on(path: &Path, j: &mut Journal) -> std::io::Result<()> {
    let mut f = OpenOptions::new().read(true).share_mode(FILE_SHARE_ALL).open(path)?;
    f.seek(SeekFrom::Start(j.at))?;
    let mut new = Vec::new();
    f.take(STEP).read_to_end(&mut new)?;
    j.take(&new);
    Ok(())
}

/// Brings `known` in line with the journals in `folder` that are being written.
pub fn look(folder: &Path, known: &mut HashMap<PathBuf, Journal>) {
    let there: Vec<PathBuf> = std::fs::read_dir(folder)
        .map(|d| d.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "jrn")).collect())
        .unwrap_or_default();
    let running: Vec<PathBuf> = there.into_iter().filter(|p| written_now(p)).collect();
    known.retain(|p, _| running.contains(p));
    for p in running {
        let j = known.entry(p.clone()).or_default();
        let _ = read_on(&p, j);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn a_journal_says_how_far_the_copy_is() {
        let mut j = Journal::default();
        j.take(b"0\tB\tc\t0\t0\tD:\\Backup\tC:\\a\n0\tD\tD:\\Backup\\a\n0\tJ\tc\t0\t100\tC:\\a\\1\tD:\\1\n");
        assert!(!j.shows(), "the plan is not whole");
        j.take(b"0\tJ\tc\t0\t300\tC:\\a\\2\tD:\\2\n0\tP\n0\tF\t");
        assert_eq!((j.shows(), j.percent(), j.dest.clone(), j.moves), (true, Some(0), PathBuf::from("D:\\Backup"), false));
        j.take(b"0\n");
        assert_eq!(j.percent(), Some(25));
        j.take(b"0\tF\t0\n0\tF\t77\n0\tF\tx\n");
        assert_eq!(j.percent(), Some(25), "said twice, or nonsense");
        j.take(b"0\tF\t1\n");
        assert_eq!(j.percent(), Some(100));
    }

    #[test]
    fn a_move_on_one_volume_and_nonsense_show_nothing() {
        let mut j = Journal::default();
        j.take(b"0\tB\tm\t1\t0\tD:\\x\tD:\\a\n0\tJ\tr\t0\t5\ta\tb\n0\tP\n");
        assert!(j.moves && !j.shows());
        let mut j = Journal::default();
        j.take(&[0xFF, b'\t', 0xFE, b'\n', b'\n', b'B', b'\n']);
        assert!(!j.shows() && j.percent().is_none());
    }

    #[test]
    fn only_a_journal_that_is_being_written_counts() {
        let dir = std::env::temp_dir().join(format!("wyspa-jobs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("1-2-3.jrn");
        let mut f = OpenOptions::new().write(true).create_new(true).share_mode(FILE_SHARE_READ).open(&path).unwrap();
        f.write_all(b"0\tB\tc\t0\t0\tD:\\B\tC:\\a\n0\tJ\tc\t0\t1\ta\tb\n0\tJ\tc\t0\t1\ta\tc\n0\tP\n").unwrap();
        let mut known = HashMap::new();
        look(&dir, &mut known);
        assert_eq!(known[&path].percent(), Some(0));
        f.write_all(b"0\tF\t1\n").unwrap();
        look(&dir, &mut known);
        assert_eq!(known[&path].percent(), Some(50));
        drop(f);
        look(&dir, &mut known);
        assert!(known.is_empty(), "cut off or over");
        std::fs::remove_dir_all(&dir).unwrap();
        look(&dir, &mut known);
    }
}
