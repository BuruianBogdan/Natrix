//! Teste de integrare pentru scanare, pe fișiere WAV generate în test.

use natrix_library::{Library, ScanReport, hash_audio};
use std::fs;
use std::path::Path;

/// Scrie un WAV mono, 16 biți, 8 kHz cu o sinusoidă de `freq` Hz.
/// Antetul WAV e scris de mână (44 de octeți), ca să nu depindem de alt crate.
fn write_sine_wav(path: &Path, freq: f32, millis: u32) {
    let sample_rate: u32 = 8_000;
    let n = sample_rate * millis / 1000;
    let mut data = Vec::with_capacity(n as usize * 2);
    for i in 0..n {
        let t = i as f32 / sample_rate as f32;
        let s = (t * freq * std::f32::consts::TAU).sin() * 0.5 * i16::MAX as f32;
        data.extend_from_slice(&(s as i16).to_le_bytes());
    }

    let mut wav = Vec::with_capacity(44 + data.len());
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes()); // dimensiunea chunk-ului fmt
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&(sample_rate * 2).to_le_bytes()); // octeți/secundă
    wav.extend_from_slice(&2u16.to_le_bytes()); // octeți/cadru
    wav.extend_from_slice(&16u16.to_le_bytes()); // biți/eșantion
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(data.len() as u32).to_le_bytes());
    wav.extend_from_slice(&data);
    fs::write(path, wav).unwrap();
}

/// Folder de test: 3 WAV-uri (unul într-un subfolder) + un fișier text.
fn music_folder() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    write_sine_wav(&dir.path().join("la.wav"), 440.0, 300);
    write_sine_wav(&dir.path().join("do.wav"), 523.25, 300);
    fs::create_dir(dir.path().join("album")).unwrap();
    write_sine_wav(&dir.path().join("album/mi.WAV"), 659.25, 500);
    fs::write(dir.path().join("note.txt"), "nu sunt muzică").unwrap();
    dir
}

#[test]
fn scaneaza_recursiv_doar_fisierele_audio() {
    let dir = music_folder();
    let mut lib = Library::open_in_memory().unwrap();

    let report = lib.scan_folder(dir.path(), |_, _| {}).unwrap();
    assert_eq!(report.added, 3);
    assert_eq!(report.failed, 0);

    let tracks = lib.tracks().unwrap();
    assert_eq!(tracks.len(), 3);
    // Fără tag-uri, titlul vine din numele fișierului.
    let mi = tracks.iter().find(|t| t.track.title == "mi").unwrap();
    assert_eq!(mi.track.duration.as_millis(), 500);
    assert!(!mi.has_cover);
}

#[test]
fn hash_stabil_si_independent_de_numele_fisierului() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.wav");
    let b = dir.path().join("copie cu alt nume.wav");
    let c = dir.path().join("alta.wav");
    write_sine_wav(&a, 440.0, 200);
    write_sine_wav(&b, 440.0, 200);
    write_sine_wav(&c, 880.0, 200);

    let ha = hash_audio(&a).unwrap();
    assert_eq!(ha, hash_audio(&a).unwrap(), "același fișier, același hash");
    assert_eq!(ha, hash_audio(&b).unwrap(), "același audio, același hash");
    assert_ne!(ha, hash_audio(&c).unwrap(), "audio diferit, hash diferit");
}

#[test]
fn rescanarea_nu_dubleaza_si_nu_rehashuieste() {
    let dir = music_folder();
    let mut lib = Library::open_in_memory().unwrap();
    lib.scan_folder(dir.path(), |_, _| {}).unwrap();

    let second = lib.scan_folder(dir.path(), |_, _| {}).unwrap();
    assert_eq!(
        second,
        ScanReport {
            unchanged: 3,
            ..Default::default()
        }
    );
    assert_eq!(lib.tracks().unwrap().len(), 3);
    assert_eq!(lib.folders().unwrap().len(), 1);
}

#[test]
fn rescanarea_detecteaza_modificari_si_stergeri() {
    let dir = music_folder();
    let mut lib = Library::open_in_memory().unwrap();
    lib.scan_folder(dir.path(), |_, _| {}).unwrap();

    // Altă durată => altă dimensiune => fișierul trebuie re-indexat.
    write_sine_wav(&dir.path().join("la.wav"), 440.0, 900);
    fs::remove_file(dir.path().join("do.wav")).unwrap();

    let report = lib.scan_folder(dir.path(), |_, _| {}).unwrap();
    assert_eq!(report.updated, 1);
    assert_eq!(report.removed, 1);
    assert_eq!(report.unchanged, 1);
    assert_eq!(lib.tracks().unwrap().len(), 2);
}

#[test]
fn cautarea_gaseste_dupa_titlu_fara_majuscule() {
    let dir = music_folder();
    let mut lib = Library::open_in_memory().unwrap();
    lib.scan_folder(dir.path(), |_, _| {}).unwrap();

    assert_eq!(lib.search("MI").unwrap().len(), 1);
    assert_eq!(lib.search("").unwrap().len(), 3);
    assert_eq!(lib.search("%").unwrap().len(), 0, "% nu e wildcard");

    let id = lib.search("la").unwrap()[0].track.id;
    assert!(lib.track(&id).unwrap().is_some());
}

#[test]
fn progresul_ajunge_la_total() {
    let dir = music_folder();
    let mut lib = Library::open_in_memory().unwrap();
    let mut last = (0, 0);
    lib.scan_folder(dir.path(), |done, total| last = (done, total))
        .unwrap();
    assert_eq!(last, (3, 3));
}

#[test]
fn potrivire_dupa_hash_apoi_dupa_titlu_artist_durata() {
    let dir = music_folder();
    let mut lib = Library::open_in_memory().unwrap();
    lib.scan_folder(dir.path(), |_, _| {}).unwrap();
    let mi = lib.search("mi").unwrap().remove(0);
    let unknown = other_id(b"alt hash");

    // 1. Același hash: găsită, oricum s-ar numi la prieten.
    let found = lib
        .find_match(&mi.track.id, "Alt titlu", Some("Alt artist"), 1)
        .unwrap()
        .unwrap();
    assert_eq!(found.path, mi.path);

    // 2. Hash diferit (altă codare), dar titlu + artist + durată la ±2 s.
    //    Fișierele de test n-au artist, deci artistul gol se potrivește cu None.
    let found = lib.find_match(&unknown, " MI ", None, 500 + 1_900).unwrap();
    assert_eq!(found.map(|t| t.path), Some(mi.path.clone()));

    // Durata prea diferită: nu e aceeași piesă.
    assert!(
        lib.find_match(&unknown, "mi", None, 500 + 2_500)
            .unwrap()
            .is_none()
    );
    // Alt artist: nu se potrivește.
    assert!(
        lib.find_match(&unknown, "mi", Some("Altcineva"), 500)
            .unwrap()
            .is_none()
    );
    // Nimic asemănător: lipsește la mine.
    assert!(
        lib.find_match(&unknown, "nu exista", None, 500)
            .unwrap()
            .is_none()
    );
}

fn other_id(bytes: &[u8]) -> natrix_core::TrackId {
    natrix_core::TrackId::from_content(bytes)
}
