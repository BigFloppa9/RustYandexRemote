//! Список звуков саундборда: `board.json` (массив имён без `.wav`). Файлы звуков живут отдельно в `sounds/`:
//! звук может лежать на колонке и не входить в саундборд (его используют сирена, таймер и другие функции).
use std::fs;
use std::io;
use std::path::PathBuf;

#[derive(Clone)]
pub struct BoardFile {
    path: PathBuf,
}

impl BoardFile {
    pub fn new(path: PathBuf) -> BoardFile {
        BoardFile { path }
    }

    /// `None`: файла нет или он битый (список ещё не создавался).
    pub fn load(&self) -> Option<Vec<String>> {
        let b = fs::read(&self.path).ok()?;
        let v: serde_json::Value = serde_json::from_slice(&b).ok()?;
        let a = v.as_array().or_else(|| v.get("sounds").and_then(|x| x.as_array()))?;
        let mut out: Vec<String> = Vec::new();
        for n in a.iter().filter_map(|x| x.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
            if !out.iter().any(|o| o == n) {
                out.push(n.to_string());
            }
        }
        Some(out)
    }

    pub fn save(&self, names: &[String]) -> io::Result<()> {
        let tmp = self.path.with_extension("tmp");
        fs::write(&tmp, serde_json::to_string_pretty(names).map_err(io::Error::other)?)?;
        fs::rename(&tmp, &self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_dedup_and_missing() {
        let d = std::env::temp_dir().join(format!("zboard-{}", std::process::id()));
        let _ = fs::create_dir_all(&d);
        let f = BoardFile::new(d.join("board.json"));
        assert_eq!(f.load(), None);
        f.save(&["a".into(), "b".into()]).unwrap();
        assert_eq!(f.load(), Some(vec!["a".to_string(), "b".to_string()]));
        fs::write(d.join("board.json"), r#"["x", "x", " ", "y"]"#).unwrap();
        assert_eq!(f.load(), Some(vec!["x".to_string(), "y".to_string()]));
        fs::write(d.join("board.json"), "{не json").unwrap();
        assert_eq!(f.load(), None);
        fs::write(d.join("board.json"), "[]").unwrap();
        assert_eq!(f.load(), Some(vec![]), "пустой список: осознанно пустой саундборд");
    }
}
