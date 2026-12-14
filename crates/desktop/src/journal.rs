//! Jurnalul local: câteva fișiere mici, rotite după mărime, și pregătirea lor
//! pentru un raport de bug. Nimic nu pleacă singur nicăieri.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Mărimea maximă a unui fișier și câte păstrăm (cu cel curent): cel mult 5 MB.
pub const MAX_BYTES: u64 = 1024 * 1024;
pub const KEEP: usize = 5;

/// Fișierul curent e `natrix.log`; cele vechi sunt `natrix.1.log` (cel mai
/// recent), `natrix.2.log`…
fn path(dir: &Path, index: usize) -> PathBuf {
    match index {
        0 => dir.join("natrix.log"),
        n => dir.join(format!("natrix.{n}.log")),
    }
}

/// Un fișier care se rotește singur când ajunge la `max` octeți. Fiecare
/// scriere e o linie întreagă de jurnal, deci liniile nu se rup între fișiere.
pub struct RollingFile {
    dir: PathBuf,
    file: File,
    size: u64,
    max: u64,
    keep: usize,
}

impl RollingFile {
    pub fn open(dir: &Path, max: u64, keep: usize) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        let file = append(dir)?;
        let size = file.metadata()?.len();
        Ok(Self {
            dir: dir.to_owned(),
            file,
            size,
            max,
            keep,
        })
    }

    fn rotate(&mut self) -> io::Result<()> {
        // Ultimul se suprascrie; restul se mută cu un loc.
        for i in (0..self.keep.saturating_sub(1)).rev() {
            let from = path(&self.dir, i);
            if from.exists() {
                // Pe Windows, `rename` nu merge peste un fișier existent deschis;
                // al nostru e deschis doar cel curent, pe care îl redeschidem.
                fs::rename(&from, path(&self.dir, i + 1))?;
            }
        }
        self.file = append(&self.dir)?;
        self.size = self.file.metadata()?.len();
        Ok(())
    }
}

fn append(dir: &Path) -> io::Result<File> {
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path(dir, 0))
}

impl Write for RollingFile {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.size > 0 && self.size + buf.len() as u64 > self.max {
            // Dacă rotirea eșuează (disc plin, fișier blocat), scriem mai
            // departe în cel curent: jurnalul nu are voie să strice aplicația.
            let _ = self.rotate();
        }
        let n = self.file.write(buf)?;
        self.size += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

/// Tot jurnalul, de la cel mai vechi rând la cel mai nou.
pub fn read_all(dir: &Path) -> String {
    let mut out = String::new();
    for i in (0..KEEP).rev() {
        if let Ok(bytes) = fs::read(path(dir, i)) {
            out.push_str(&String::from_utf8_lossy(&bytes));
        }
    }
    out
}

/// Ascunde ce nu are ce căuta într-un raport trimis altcuiva: folderul
/// personal (conține numele de utilizator) și orice seamănă cu o cheie.
pub fn redact(text: &str, home: Option<&str>) -> String {
    let mut text = text.to_string();
    if let Some(home) = home.filter(|h| h.len() > 1) {
        // Cu `{:?}`, backslash-urile din căile Windows apar dublate.
        text = text
            .replace(&home.replace('\\', "\\\\"), "~")
            .replace(home, "~");
    }
    // Șirurile hex lungi: token-ul dispozitivului, hash-urile, amprentele.
    let mut out = String::with_capacity(text.len());
    let mut run = String::new();
    for c in text.chars().chain(['\0']) {
        if c.is_ascii_hexdigit() {
            run.push(c);
            continue;
        }
        if run.len() >= 32 {
            out.push_str("<ascuns>");
        } else {
            out.push_str(&run);
        }
        run.clear();
        if c != '\0' {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_roteste_si_pastreaza_doar_ultimele() {
        let dir = tempfile::tempdir().unwrap();
        let mut log = RollingFile::open(dir.path(), 25, 3).unwrap();
        for i in 0..10 {
            writeln!(log, "linia {i:04}").unwrap(); // 11 octeți: două pe fișier
        }
        let files = fs::read_dir(dir.path()).unwrap().count();
        assert_eq!(files, 3);
        let all = read_all(dir.path());
        assert_eq!(all.lines().next(), Some("linia 0004"));
        assert_eq!(all.lines().last(), Some("linia 0009"));
        assert_eq!(all.lines().count(), 6);
    }

    #[test]
    fn continua_fisierul_dupa_repornire() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..3 {
            let mut log = RollingFile::open(dir.path(), 1000, 3).unwrap();
            writeln!(log, "pornirea {i}").unwrap();
        }
        assert_eq!(read_all(dir.path()).lines().count(), 3);
    }

    #[test]
    fn raportul_nu_contine_date_personale() {
        let token = "e59cb6195ee2baf80466d965aac833db";
        let text = format!("biblioteca: /Users/ana/Music token {token} camera K7MPQ2 cafea");
        assert_eq!(
            redact(&text, Some("/Users/ana")),
            "biblioteca: ~/Music token <ascuns> camera K7MPQ2 cafea"
        );
        assert_eq!(
            redact(
                r#""C:\\Users\\Ana\\Music" C:\Users\Ana"#,
                Some(r"C:\Users\Ana")
            ),
            r#""~\\Music" ~"#
        );
    }
}
