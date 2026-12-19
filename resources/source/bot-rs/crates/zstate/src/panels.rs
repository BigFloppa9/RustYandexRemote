//! Где у каждого пользователя лежит панель-сообщение (`panels.json`): после перезапуска бота старая панель
//! находится и убирается, когда пользователь пишет `/start`, вместо того чтобы остаться в чате лишней копией.
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

#[derive(Clone)]
pub struct PanelsFile {
    path: PathBuf,
}

impl PanelsFile {
    pub fn new(path: PathBuf) -> PanelsFile {
        PanelsFile { path }
    }

    pub fn load(&self) -> HashMap<i64, i32> {
        let Ok(b) = fs::read(&self.path) else { return HashMap::new() };
        let Ok(v) = serde_json::from_slice::<HashMap<String, i32>>(&b) else { return HashMap::new() };
        v.into_iter().filter_map(|(k, id)| Some((k.parse().ok()?, id))).collect()
    }

    pub fn save(&self, m: &HashMap<i64, i32>) {
        let v: HashMap<String, i32> = m.iter().map(|(k, id)| (k.to_string(), *id)).collect();
        let tmp = self.path.with_extension("tmp");
        if serde_json::to_string(&v).ok().and_then(|t| fs::write(&tmp, t).ok()).is_some() {
            let _ = fs::rename(&tmp, &self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_broken_file() {
        let d = std::env::temp_dir().join(format!("zpanels-{}", std::process::id()));
        let _ = fs::create_dir_all(&d);
        let f = PanelsFile::new(d.join("panels.json"));
        assert!(f.load().is_empty());
        f.save(&HashMap::from([(5, 77), (-9, 3)]));
        assert_eq!(f.load(), HashMap::from([(5, 77), (-9, 3)]));
        fs::write(d.join("panels.json"), "{не json").unwrap();
        assert!(f.load().is_empty());
    }
}
