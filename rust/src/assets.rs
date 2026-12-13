//! Private application assets and bounded, validated, transactional ZIP restores.
//! Behaviour and archive format follow the Python implementation (manifest format 1).
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};
use thiserror::Error;
use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};

pub const KINDS: [&str; 5] = ["sounds", "scripts", "firmware", "settings", "dialogs"];
const MAX_FILE: usize = 64 * 1024 * 1024;
const MAX_TOTAL: usize = 256 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum AssetError {
    #[error("{0}")]
    Invalid(&'static str),
    #[error("storage operation failed")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub kind: String,
    pub name: String,
    pub bytes: u64,
}

pub fn filename(name: &str) -> Result<&str, AssetError> {
    let bytes = name.as_bytes();
    let valid = (1..=96).contains(&bytes.len())
        && (bytes[0].is_ascii_alphanumeric() || bytes[0] == b'_')
        && bytes
            .iter()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'-'));
    if valid {
        Ok(name)
    } else {
        Err(AssetError::Invalid(
            "Имя: 1–96 латинских букв, цифр, _, -, .; без путей",
        ))
    }
}

pub struct Assets {
    root: PathBuf,
    lock: Mutex<()>,
}

fn is_link(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
}

fn write_private(path: &Path, data: &[u8]) -> Result<(), AssetError> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(data)?;
    file.sync_all()?;
    Ok(())
}

fn create_private_dir(path: &Path) -> Result<(), AssetError> {
    fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn sha(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl Assets {
    pub fn new(state: &Path) -> Result<Self, AssetError> {
        let root = state.join("assets");
        create_private_dir(&root)?;
        Ok(Self {
            root,
            lock: Mutex::new(()),
        })
    }

    fn guard(&self) -> std::sync::MutexGuard<'_, ()> {
        self.lock.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn path(&self, kind: &str, name: &str) -> Result<PathBuf, AssetError> {
        if !KINDS.contains(&kind) {
            return Err(AssetError::Invalid("Неизвестный тип файла"));
        }
        let directory = self.root.join(kind);
        let path = directory.join(filename(name)?);
        if is_link(&self.root) || is_link(&directory) || is_link(&path) {
            return Err(AssetError::Invalid("Ссылки в хранилище запрещены"));
        }
        Ok(path)
    }

    fn inventory_unlocked(&self, kind: Option<&str>) -> Result<Vec<Item>, AssetError> {
        let mut items = Vec::new();
        for k in KINDS
            .iter()
            .filter(|k| kind.is_none_or(|wanted| wanted == **k))
        {
            let directory = self.root.join(k);
            if is_link(&self.root) || is_link(&directory) || !directory.is_dir() {
                continue;
            }
            for entry in fs::read_dir(&directory)? {
                let entry = entry?;
                let name = entry.file_name().to_string_lossy().into_owned();
                let meta = fs::symlink_metadata(entry.path())?;
                if meta.is_file() && !name.starts_with(".pending-") {
                    items.push(Item {
                        kind: (*k).into(),
                        name,
                        bytes: meta.len(),
                    });
                }
            }
        }
        items.sort_by(|a, b| (&a.kind, &a.name).cmp(&(&b.kind, &b.name)));
        Ok(items)
    }

    pub fn inventory(&self, kind: Option<&str>) -> Result<Vec<Item>, AssetError> {
        let _g = self.guard();
        self.inventory_unlocked(kind)
    }

    pub fn put(
        &self,
        kind: &str,
        name: &str,
        data: &[u8],
        replace: bool,
    ) -> Result<Value, AssetError> {
        if data.is_empty() || data.len() > MAX_FILE {
            return Err(AssetError::Invalid("Файл: 1 байт — 64 МиБ"));
        }
        let _g = self.guard();
        let path = self.path(kind, name)?;
        let existing = fs::symlink_metadata(&path).ok();
        if existing.is_some() && !replace {
            return Err(AssetError::Invalid(
                "Файл уже существует; сначала удалите его",
            ));
        }
        let current: u64 = self.inventory_unlocked(None)?.iter().map(|i| i.bytes).sum();
        let replaced = existing.map(|m| m.len()).unwrap_or(0);
        if (current - replaced) as usize + data.len() > MAX_TOTAL {
            return Err(AssetError::Invalid("Квота файлов 256 МиБ исчерпана"));
        }
        create_private_dir(
            path.parent()
                .ok_or(AssetError::Invalid("Некорректный путь"))?,
        )?;
        let temporary = path.with_file_name(format!(".pending-{}", uuid::Uuid::new_v4().simple()));
        let result = write_private(&temporary, data)
            .and_then(|_| fs::rename(&temporary, &path).map_err(Into::into));
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result?;
        Ok(json!({"kind": kind, "name": name, "bytes": data.len(), "sha256": sha(data)}))
    }

    pub fn get(&self, kind: &str, name: &str) -> Result<Vec<u8>, AssetError> {
        let _g = self.guard();
        let path = self.path(kind, name)?;
        let meta = fs::symlink_metadata(&path)
            .map_err(|_| AssetError::Invalid("Файл отсутствует или превышает лимит"))?;
        if !meta.is_file() || meta.len() as usize > MAX_FILE {
            return Err(AssetError::Invalid("Файл отсутствует или превышает лимит"));
        }
        Ok(fs::read(path)?)
    }

    pub fn delete(&self, kind: &str, name: &str) -> Result<(), AssetError> {
        let _g = self.guard();
        match fs::remove_file(self.path(kind, name)?) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn backup(&self) -> Result<Vec<u8>, AssetError> {
        let _g = self.guard();
        let mut manifest = BTreeMap::new();
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for item in self.inventory_unlocked(None)? {
            let path = self.path(&item.kind, &item.name)?;
            let data = fs::read(path)?;
            let name = format!("{}/{}", item.kind, item.name);
            writer
                .start_file(&name, options)
                .map_err(|_| AssetError::Invalid("Не удалось создать архив"))?;
            writer.write_all(&data)?;
            manifest.insert(name, sha(&data));
        }
        writer
            .start_file("manifest.json", options)
            .map_err(|_| AssetError::Invalid("Не удалось создать архив"))?;
        writer.write_all(
            json!({"format": 1, "files": manifest})
                .to_string()
                .as_bytes(),
        )?;
        let out = writer
            .finish()
            .map_err(|_| AssetError::Invalid("Не удалось создать архив"))?
            .into_inner();
        if out.len() > MAX_TOTAL {
            return Err(AssetError::Invalid("Архив превышает лимит"));
        }
        Ok(out)
    }

    /// Validate and atomically swap assets. Previous data remains beside the root for rollback.
    pub fn restore(&self, data: &[u8]) -> Result<usize, AssetError> {
        if data.len() > MAX_TOTAL {
            return Err(AssetError::Invalid("Архив превышает лимит"));
        }
        let _g = self.guard();
        let parent = self
            .root
            .parent()
            .ok_or(AssetError::Invalid("Некорректный путь"))?;
        let stage_root = parent.join(format!("restore-{}", uuid::Uuid::new_v4().simple()));
        let stage = stage_root.join("assets");
        create_private_dir(&stage)?;
        let result = (|| -> Result<usize, AssetError> {
            let bad = || AssetError::Invalid("Не удалось проверить резервную копию");
            let mut archive = ZipArchive::new(Cursor::new(data)).map_err(|_| bad())?;
            if archive.len() > 512 {
                return Err(AssetError::Invalid(
                    "Слишком много файлов или распакованных данных",
                ));
            }
            let mut names = Vec::new();
            let mut total = 0u64;
            for i in 0..archive.len() {
                let file = archive.by_index_raw(i).map_err(|_| bad())?;
                total += file.size();
                names.push(file.name().to_owned());
            }
            if total as usize > MAX_TOTAL {
                return Err(AssetError::Invalid(
                    "Слишком много файлов или распакованных данных",
                ));
            }
            let unique: HashSet<_> = names.iter().collect();
            if unique.len() != names.len() {
                return Err(AssetError::Invalid("Повторяющиеся имена в ZIP"));
            }
            let mut manifest_raw = Vec::new();
            archive
                .by_name("manifest.json")
                .map_err(|_| bad())?
                .take(1024 * 1024)
                .read_to_end(&mut manifest_raw)?;
            let manifest: Value = serde_json::from_slice(&manifest_raw).map_err(|_| bad())?;
            let files = manifest
                .get("files")
                .and_then(Value::as_object)
                .ok_or_else(bad)?;
            let expected: HashSet<_> = names
                .iter()
                .filter(|n| *n != "manifest.json")
                .map(String::as_str)
                .collect();
            let declared: HashSet<_> = files.keys().map(String::as_str).collect();
            if manifest.get("format") != Some(&json!(1)) || expected != declared {
                return Err(AssetError::Invalid("Некорректный манифест резервной копии"));
            }
            for (i, name) in names.iter().enumerate() {
                if name == "manifest.json" {
                    continue;
                }
                let parts: Vec<_> = name.split('/').collect();
                let mut file = archive.by_index(i).map_err(|_| bad())?;
                if parts.len() != 2
                    || !KINDS.contains(&parts[0])
                    || file.size() as usize > MAX_FILE
                    || file.name().starts_with('/')
                    || file.unix_mode().is_some_and(|m| m & 0o170000 == 0o120000)
                {
                    return Err(AssetError::Invalid(
                        "Недопустимый путь или размер файла в ZIP",
                    ));
                }
                let leaf = filename(parts[1])?;
                let mut body = Vec::new();
                (&mut file)
                    .take(MAX_FILE as u64 + 1)
                    .read_to_end(&mut body)?;
                if body.len() > MAX_FILE {
                    return Err(AssetError::Invalid(
                        "Недопустимый путь или размер файла в ZIP",
                    ));
                }
                if files.get(name).and_then(Value::as_str) != Some(sha(&body).as_str()) {
                    return Err(AssetError::Invalid("SHA-256 файла не совпал"));
                }
                let dir = stage.join(parts[0]);
                create_private_dir(&dir)?;
                write_private(&dir.join(leaf), &body)?;
            }
            Ok(names.len() - 1)
        })();
        let count = match result {
            Ok(count) => count,
            Err(e) => {
                let _ = fs::remove_dir_all(&stage_root);
                return Err(e);
            }
        };
        let previous = parent.join(format!("assets-previous-{}", uuid::Uuid::new_v4().simple()));
        fs::rename(&self.root, &previous)?;
        if let Err(e) = fs::rename(&stage, &self.root) {
            let _ = fs::rename(&previous, &self.root);
            let _ = fs::remove_dir_all(&stage_root);
            return Err(e.into());
        }
        let _ = fs::remove_dir_all(&stage_root);
        Ok(count)
    }

    /// Remove only converter/restore leftovers created by this application.
    pub fn cleanup(&self) -> Result<usize, AssetError> {
        let _g = self.guard();
        let mut removed = 0;
        for kind in KINDS {
            let directory = self.root.join(kind);
            if is_link(&directory) || !directory.is_dir() {
                continue;
            }
            for entry in fs::read_dir(directory)? {
                let entry = entry?;
                if entry.file_name().to_string_lossy().starts_with(".pending-")
                    && fs::symlink_metadata(entry.path())?.is_file()
                {
                    fs::remove_file(entry.path())?;
                    removed += 1;
                }
            }
        }
        Ok(removed)
    }
}

/// Convert the exact 2.7 application backup layout into the current format; nothing is extracted.
pub fn import_legacy(data: &[u8]) -> Result<Vec<u8>, AssetError> {
    let bad = || AssetError::Invalid("Не удалось прочитать резервную копию 2.7");
    let mut old = ZipArchive::new(Cursor::new(data)).map_err(|_| bad())?;
    if data.len() > MAX_TOTAL || old.len() > 512 {
        return Err(AssetError::Invalid("Слишком большой архив"));
    }
    let mut total = 0u64;
    for i in 0..old.len() {
        total += old.by_index_raw(i).map_err(|_| bad())?.size();
    }
    if total as usize > MAX_TOTAL {
        return Err(AssetError::Invalid("Слишком большой архив"));
    }
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut manifest = BTreeMap::new();
    let mut seen = HashSet::new();
    for i in 0..old.len() {
        let mut file = old.by_index(i).map_err(|_| bad())?;
        if file.is_dir() {
            continue;
        }
        let raw = file.name().to_owned();
        let parts: Vec<&str> = raw.split('/').collect();
        if file.size() as usize > MAX_FILE
            || parts.contains(&"..")
            || raw.contains('\\')
            || raw.starts_with('/')
            || file.unix_mode().is_some_and(|m| m & 0o170000 == 0o120000)
        {
            return Err(AssetError::Invalid("Недопустимый legacy ZIP"));
        }
        let (kind, mut name) = match parts.as_slice() {
            ["sounds", n] => ("sounds", (*n).to_owned()),
            ["configs", n @ ("custom_actions.json"
            | "dialog_history.json"
            | "suggestions.json"
            | "camera_settings.json")] => ("settings", format!("legacy_{n}")),
            ["station", "custom_scripts", n] if n.ends_with(".sh") => ("scripts", (*n).to_owned()),
            _ => {
                return Err(AssetError::Invalid(
                    "Неизвестный файл в резервной копии 2.7",
                ))
            }
        };
        name = name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        if name.is_empty() || name.starts_with('.') {
            name = format!("import_{name}");
        }
        filename(&name)?;
        let target = format!("{kind}/{name}");
        if !seen.insert(target.clone()) {
            return Err(AssetError::Invalid("Имена в архиве конфликтуют"));
        }
        let mut body = Vec::new();
        (&mut file)
            .take(MAX_FILE as u64 + 1)
            .read_to_end(&mut body)?;
        if body.len() > MAX_FILE {
            return Err(AssetError::Invalid("Недопустимый legacy ZIP"));
        }
        writer.start_file(&target, options).map_err(|_| bad())?;
        writer.write_all(&body)?;
        manifest.insert(target, sha(&body));
    }
    writer
        .start_file("manifest.json", options)
        .map_err(|_| bad())?;
    writer.write_all(
        json!({"format": 1, "files": manifest})
            .to_string()
            .as_bytes(),
    )?;
    Ok(writer.finish().map_err(|_| bad())?.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn put_get_replace_quota_and_names() {
        let dir = tempfile::tempdir().unwrap();
        let assets = Assets::new(dir.path()).unwrap();
        assert!(assets.put("sounds", "../x.wav", b"a", false).is_err());
        assert!(assets.put("bad", "x.wav", b"a", false).is_err());
        assert!(assets.put("sounds", "x.wav", b"", false).is_err());
        assets.put("sounds", "x.wav", b"one", false).unwrap();
        assert!(assets.put("sounds", "x.wav", b"two", false).is_err());
        assets.put("sounds", "x.wav", b"two", true).unwrap();
        assert_eq!(assets.get("sounds", "x.wav").unwrap(), b"two");
        assert_eq!(assets.inventory(Some("sounds")).unwrap().len(), 1);
        assets.delete("sounds", "x.wav").unwrap();
        assets.delete("sounds", "x.wav").unwrap();
        assert!(assets.get("sounds", "x.wav").is_err());
    }

    #[test]
    fn backup_restore_round_trip_keeps_previous_and_rejects_tampering() {
        let dir = tempfile::tempdir().unwrap();
        let assets = Assets::new(dir.path()).unwrap();
        assets.put("sounds", "a.wav", b"RIFFdata", false).unwrap();
        assets.put("scripts", "s.sh", b"echo ok\n", false).unwrap();
        let archive = assets.backup().unwrap();
        assets.delete("sounds", "a.wav").unwrap();
        assets.put("sounds", "new.wav", b"new", false).unwrap();
        assert_eq!(assets.restore(&archive).unwrap(), 2);
        assert_eq!(assets.get("sounds", "a.wav").unwrap(), b"RIFFdata");
        assert!(assets.get("sounds", "new.wav").is_err());
        let previous = fs::read_dir(dir.path())
            .unwrap()
            .filter_map(Result::ok)
            .any(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("assets-previous-")
            });
        assert!(previous);
        assert!(assets.restore(b"not zip").is_err());
    }

    #[test]
    fn digest_mismatch_leaves_current_assets_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let assets = Assets::new(dir.path()).unwrap();
        assets.put("sounds", "keep.wav", b"keep", false).unwrap();
        let mut w = ZipWriter::new(Cursor::new(Vec::new()));
        let o = SimpleFileOptions::default();
        w.start_file("sounds/a.wav", o).unwrap();
        w.write_all(b"changed").unwrap();
        w.start_file("manifest.json", o).unwrap();
        w.write_all(
            json!({"format":1,"files":{"sounds/a.wav":sha(b"original")}})
                .to_string()
                .as_bytes(),
        )
        .unwrap();
        let archive = w.finish().unwrap().into_inner();
        assert!(assets.restore(&archive).is_err());
        assert_eq!(assets.get("sounds", "keep.wav").unwrap(), b"keep");
        assert_eq!(assets.inventory(None).unwrap().len(), 1);
    }

    #[test]
    fn restores_archive_created_by_python_implementation() {
        let dir = tempfile::tempdir().unwrap();
        let assets = Assets::new(dir.path()).unwrap();
        let archive = include_bytes!("../tests/fixtures/python-assets-backup.zip");
        assert_eq!(assets.restore(archive).unwrap(), 2);
        assert_eq!(assets.get("sounds", "a.wav").unwrap(), b"RIFFdata");
        assert_eq!(assets.get("scripts", "s.sh").unwrap(), b"echo ok\n");
    }

    #[test]
    fn restore_rejects_paths_and_manifest_mismatch() {
        let dir = tempfile::tempdir().unwrap();
        let assets = Assets::new(dir.path()).unwrap();
        let build = |entries: &[(&str, &[u8])]| {
            let mut w = ZipWriter::new(Cursor::new(Vec::new()));
            let o = SimpleFileOptions::default();
            for (n, d) in entries {
                w.start_file(*n, o).unwrap();
                w.write_all(d).unwrap();
            }
            w.finish().unwrap().into_inner()
        };
        let h = sha(b"x");
        let traversal = build(&[
            ("sounds/../a", b"x"),
            (
                "manifest.json",
                json!({"format":1,"files":{"sounds/../a":h}})
                    .to_string()
                    .as_bytes(),
            ),
        ]);
        assert!(assets.restore(&traversal).is_err());
        let extra = build(&[
            ("sounds/a.wav", b"x"),
            (
                "manifest.json",
                json!({"format":1,"files":{}}).to_string().as_bytes(),
            ),
        ]);
        assert!(assets.restore(&extra).is_err());
        let unknown = build(&[
            ("other/a.wav", b"x"),
            (
                "manifest.json",
                json!({"format":1,"files":{"other/a.wav":h}})
                    .to_string()
                    .as_bytes(),
            ),
        ]);
        assert!(assets.restore(&unknown).is_err());
    }

    #[test]
    fn legacy_import_maps_exact_layout_only() {
        let build = |entries: &[(&str, &[u8])]| {
            let mut w = ZipWriter::new(Cursor::new(Vec::new()));
            for (n, d) in entries {
                w.start_file(*n, SimpleFileOptions::default()).unwrap();
                w.write_all(d).unwrap();
            }
            w.finish().unwrap().into_inner()
        };
        let good = build(&[
            ("sounds/a b.mp3", b"s"),
            ("configs/suggestions.json", b"[]"),
            ("station/custom_scripts/x.sh", b"echo"),
        ]);
        let converted = import_legacy(&good).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let assets = Assets::new(dir.path()).unwrap();
        assert_eq!(assets.restore(&converted).unwrap(), 3);
        assert!(assets.get("sounds", "a_b.mp3").is_ok());
        assert!(assets.get("settings", "legacy_suggestions.json").is_ok());
        assert!(import_legacy(&build(&[("evil/../../x", b"x")])).is_err());
        assert!(import_legacy(&build(&[("unknown/x", b"x")])).is_err());
    }
}
