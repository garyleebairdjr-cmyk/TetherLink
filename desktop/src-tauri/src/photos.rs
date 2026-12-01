//! Pictures the user keeps only on this computer, one small JPEG per phone number.
use base64::{engine::general_purpose::STANDARD, Engine};
use std::{collections::BTreeMap, path::{Path, PathBuf}};

const MAX: usize = 1_000_000;

fn file(dir: &Path, key: &str) -> Result<PathBuf, String> {
    // Digits only, so a key can never name another file.
    if !(3..=15).contains(&key.len()) || !key.bytes().all(|b| b.is_ascii_digit()) {
        return Err("That number cannot have a picture".into());
    }
    Ok(dir.join("photos").join(format!("{key}.jpg")))
}
pub fn set(dir: &Path, key: &str, data: &str) -> Result<(), String> {
    let f = file(dir, key)?;
    if data.is_empty() {
        return if f.exists() { std::fs::remove_file(f).map_err(|e| e.to_string()) } else { Ok(()) };
    }
    let b = STANDARD.decode(data).map_err(|_| "That picture could not be read")?;
    if b.len() > MAX || !b.starts_with(&[0xFF, 0xD8]) {
        return Err("That picture could not be used".into());
    }
    std::fs::create_dir_all(dir.join("photos")).map_err(|e| e.to_string())?;
    tetherlink_core::identity::write_private(&f, &b).map_err(|e| e.to_string())
}
pub fn all(dir: &Path) -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    for e in std::fs::read_dir(dir.join("photos")).into_iter().flatten().flatten().take(5000) {
        let p = e.path();
        let Some(key) = p.file_stem().and_then(|s| s.to_str()).filter(|k| file(dir, k).is_ok_and(|f| f == p)) else { continue };
        if let Ok(b) = std::fs::read(&p) {
            m.insert(key.to_string(), format!("data:image/jpeg;base64,{}", STANDARD.encode(b)));
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keys_cannot_escape_and_only_jpegs_are_kept() {
        let d = std::env::temp_dir().join(format!("tl-photos-{}", std::process::id()));
        let jpeg = STANDARD.encode([0xFF, 0xD8, 0xFF, 0]);
        for bad in ["", "../x", "12", "12a4", "1234567890123456", "/etc"] {
            assert!(set(&d, bad, &jpeg).is_err(), "{bad}");
        }
        assert!(set(&d, "5550100", &STANDARD.encode("<svg/>")).is_err());
        set(&d, "5550100", &jpeg).unwrap();
        set(&d, "5550100", &jpeg).unwrap(); // replacing works
        assert_eq!(all(&d).keys().collect::<Vec<_>>(), ["5550100"]);
        set(&d, "5550100", "").unwrap();
        assert!(all(&d).is_empty());
        std::fs::remove_dir_all(d).unwrap();
    }
}
