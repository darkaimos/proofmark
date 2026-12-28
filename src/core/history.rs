//! Versiones anteriores de los textos de un proyecto. Se guardan fuera de su carpeta,
//! para que sigan ahí aunque se borre algo por error.

use std::collections::{BTreeMap, HashSet};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use similar::{ChangeTag, TextDiff};

use super::project::{self, FileKind};

const MAX_FILE: u64 = 2_000_000;
const HOUR: u64 = 3600;
const DAY: u64 = 24 * HOUR;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    /// Segundos desde 1970.
    pub time: u64,
    /// Ruta con `/` → huella de su contenido.
    pub files: BTreeMap<String, String>,
}

pub struct History {
    root: PathBuf,
    dir: PathBuf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Same,
    Added,
    Removed,
    Gap,
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().take(16).map(|b| format!("{b:02x}")).collect()
}

impl History {
    pub fn of(root: &Path) -> Option<Self> {
        let base = dirs::data_local_dir()?.join("Proofmark").join("historial");
        Some(Self::at(root, &base))
    }

    pub fn at(root: &Path, base: &Path) -> Self {
        Self { root: root.to_path_buf(), dir: base.join(hash(root.to_string_lossy().as_bytes())) }
    }

    /// De la más antigua a la más reciente.
    pub fn versions(&self) -> Vec<Version> {
        std::fs::read(self.dir.join("versiones.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// Guarda una versión si algo ha cambiado desde la última. `every`: segundos mínimos entre dos.
    pub fn save(&self, time: u64, every: u64) -> std::io::Result<bool> {
        // Dos a la vez se pisarían la lista.
        static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let mut versions = self.versions();
        if versions.last().is_some_and(|v| time < v.time + every) {
            return Ok(false);
        }
        let mut files = BTreeMap::new();
        let mut texts = Vec::new();
        for entry in project::scan(&self.root).iter().filter(|e| !e.is_dir) {
            let kept = matches!(project::kind(&entry.path), FileKind::Tex | FileKind::Bib | FileKind::Text);
            if !kept || std::fs::metadata(&entry.path).map_or(true, |m| m.len() > MAX_FILE) {
                continue;
            }
            let (Ok(bytes), Ok(relative)) = (std::fs::read(&entry.path), entry.path.strip_prefix(&self.root)) else { continue };
            let name = relative.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
            let hash = hash(&bytes);
            files.insert(name, hash.clone());
            texts.push((hash, bytes));
        }
        if files.is_empty() || versions.last().is_some_and(|v| v.files == files) {
            return Ok(false);
        }
        let objects = self.dir.join("textos");
        std::fs::create_dir_all(&objects)?;
        for (hash, bytes) in texts {
            let target = objects.join(&hash);
            if !target.exists() {
                let mut zip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
                zip.write_all(&bytes)?;
                project::write_atomic(&target, &zip.finish()?)?;
            }
        }
        versions.push(Version { time, files });
        let versions = thin(versions, time);
        project::write_atomic(&self.dir.join("versiones.json"), &serde_json::to_vec(&versions)?)?;
        // Lo que ya no usa ninguna versión.
        let used: HashSet<&String> = versions.iter().flat_map(|v| v.files.values()).collect();
        for entry in std::fs::read_dir(&objects)?.flatten() {
            if !used.contains(&entry.file_name().to_string_lossy().into_owned()) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
        Ok(true)
    }

    /// El contenido exacto que tenía.
    pub fn bytes(&self, version: &Version, file: &str) -> Option<Vec<u8>> {
        let bytes = std::fs::read(self.dir.join("textos").join(version.files.get(file)?)).ok()?;
        let mut out = Vec::new();
        flate2::read::GzDecoder::new(bytes.as_slice()).read_to_end(&mut out).ok()?;
        Some(out)
    }

    pub fn text(&self, version: &Version, file: &str) -> Option<String> {
        self.bytes(version, file).map(|b| String::from_utf8_lossy(&b).replace("\r\n", "\n"))
    }

    /// Cómo se llama un archivo en las versiones.
    pub fn name(&self, path: &Path) -> Option<String> {
        let inside = path.strip_prefix(&self.root).ok()?;
        Some(inside.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"))
    }

    /// Archivos de esa versión que ahora son distintos o no están.
    pub fn changed(&self, version: &Version) -> Vec<String> {
        let differs = |(name, old): &(&String, &String)| std::fs::read(self.path(name)).map_or(true, |b| hash(&b) != **old);
        version.files.iter().filter(differs).map(|(name, _)| name.clone()).collect()
    }

    pub fn path(&self, file: &str) -> PathBuf {
        file.split('/').fold(self.root.clone(), |path, part| path.join(part))
    }
}

/// Todas las del último día, una por hora en la última semana y una al día hasta tres meses.
fn thin(versions: Vec<Version>, now: u64) -> Vec<Version> {
    let mut seen = HashSet::new();
    let mut out: Vec<Version> = versions
        .into_iter()
        .rev()
        .filter(|v| {
            let age = now.saturating_sub(v.time);
            match age {
                _ if age < DAY => true,
                _ if age < 7 * DAY => seen.insert((HOUR, v.time / HOUR)),
                _ if age < 90 * DAY => seen.insert((DAY, v.time / DAY)),
                _ => false,
            }
        })
        .collect();
    out.reverse();
    out
}

/// Qué ha cambiado de `old` a `new`, con dos líneas alrededor de cada cambio.
pub fn differences(old: &str, new: &str) -> Vec<(Mark, String)> {
    let diff = TextDiff::from_lines(old, new);
    let mut out = Vec::new();
    for (ix, group) in diff.grouped_ops(2).iter().enumerate() {
        if ix > 0 {
            out.push((Mark::Gap, String::new()));
        }
        for change in group.iter().flat_map(|op| diff.iter_changes(op)) {
            let mark = match change.tag() {
                ChangeTag::Equal => Mark::Same,
                ChangeTag::Insert => Mark::Added,
                ChangeTag::Delete => Mark::Removed,
            };
            out.push((mark, change.value().trim_end_matches(['\n', '\r']).to_string()));
        }
    }
    out
}

/// Fecha local en palabras: hora si es de hoy, y día y hora si no.
pub fn when(time: u64) -> (jiff::civil::Date, String) {
    let zoned = jiff::Timestamp::from_second(time as i64).unwrap_or_default().to_zoned(jiff::tz::TimeZone::system());
    (zoned.date(), format!("{:02}:{:02}", zoned.hour(), zoned.minute()))
}

pub fn today() -> jiff::civil::Date {
    jiff::Zoned::now().date()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_saved_and_recovered() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("proyecto");
        std::fs::create_dir_all(root.join("cap")).unwrap();
        std::fs::write(root.join("main.tex"), "uno\n").unwrap();
        std::fs::write(root.join("cap/a.tex"), "a\n").unwrap();
        std::fs::write(root.join("foto.png"), "x").unwrap();
        let history = History::at(&root, &dir.path().join("historial"));
        assert!(history.save(1000, 60).unwrap());
        assert!(!history.save(5000, 60).unwrap(), "sin cambios");
        std::fs::write(root.join("main.tex"), "dos\n").unwrap();
        assert!(!history.save(1030, 60).unwrap(), "demasiado pronto");
        assert!(history.save(6000, 60).unwrap());
        std::fs::remove_file(root.join("cap/a.tex")).unwrap();
        let versions = history.versions();
        assert_eq!(versions.len(), 2);
        assert_eq!(versions[0].files.keys().collect::<Vec<_>>(), ["cap/a.tex", "main.tex"]);
        assert_eq!(history.changed(&versions[0]), ["cap/a.tex", "main.tex"]);
        assert_eq!(history.changed(&versions[1]), ["cap/a.tex"]);
        assert_eq!(history.text(&versions[0], "main.tex").unwrap(), "uno\n");
        assert_eq!(history.path("cap/a.tex"), root.join("cap").join("a.tex"));
    }

    #[test]
    fn old_versions_are_thinned() {
        let now = 1000 * DAY;
        let version = |age: u64| Version { time: now - age, files: BTreeMap::new() };
        let ages = [100 * DAY, 20 * DAY, 20 * DAY - 60, 3 * DAY, 3 * DAY - 60, 3 * DAY - 2 * HOUR, 120, 60];
        let kept: Vec<u64> = thin(ages.into_iter().map(version).collect(), now).iter().map(|v| now - v.time).collect();
        assert_eq!(kept, [20 * DAY - 60, 3 * DAY - 60, 3 * DAY - 2 * HOUR, 120, 60]);
    }

    #[test]
    fn differences_show_only_what_changed() {
        let old: String = (0..20).map(|i| format!("l{i}\n")).collect();
        let new = old.replace("l3\n", "tres\n").replace("l15\n", "");
        let found = differences(&old, &new);
        assert_eq!(found.iter().filter(|(m, _)| *m == Mark::Gap).count(), 1);
        assert!(found.contains(&(Mark::Removed, "l3".into())) && found.contains(&(Mark::Added, "tres".into())));
        assert!(!found.iter().any(|(_, l)| l == "l9"));
    }
}
