//! «Мои функции»: скрипты и команды, которые бот запускает на колонке по кнопке или по голосу.
//! Файл `custom_actions.json` в формате Python-версии (`id`, `title`, `cmd`, `desc`); новые необязательные поля
//! (`enabled`: модуль включён, `voice`: слова-триггеры, `silence`: заглушить колонку при голосовом запуске, `confirm`: спрашивать перед запуском,
//! `file`, `version`, `author`, `cfg`: загруженный модуль с шапкой, см. `modmeta`) Python-версия просто игнорирует.
use crate::modmeta::{self, CfgField, CfgKind, ModMeta};
use crate::settings::norm_word;
use std::fs;
use std::io;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Action {
    pub id: String,
    pub title: String,
    pub cmd: String,
    pub desc: String,
    pub voice: Vec<String>,
    pub silence: bool,
    pub confirm: bool,
    /// Выключенный модуль не запускается ни кнопкой, ни голосом.
    pub enabled: bool,
    /// Файл загруженного модуля на колонке (пусто у функций, добавленных вручную). По нему повторная загрузка обновляет модуль, а не плодит копию.
    pub file: String,
    pub version: String,
    pub author: String,
    /// Конфиг модуля: схема из шапки файла и значения, выбранные в меню.
    pub cfg: Vec<CfgField>,
}

/// Что получилось при добавлении загруженного модуля.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    pub id: String,
    /// `Some(прежняя версия)`: модуль уже был, его обновили, настройки сохранены.
    pub updated_from: Option<String>,
}

fn sh_quote(v: &str) -> String {
    format!("'{}'", v.replace('\'', "'\\''"))
}

impl Action {
    /// Команда запуска: значения конфига уходят скрипту переменными `CFG_<КЛЮЧ>`.
    pub fn command(&self) -> String {
        if self.cfg.is_empty() {
            return self.cmd.clone();
        }
        let vars: Vec<String> = self.cfg.iter().map(|f| format!("CFG_{}={}", f.key, sh_quote(f.effective()))).collect();
        format!("export {}; {}", vars.join(" "), self.cmd)
    }
}

pub(crate) const REBOOT_ID: &str = "act_reboot";

/// Скрипт «Reboot»: мгновенная перезагрузка. `-f` не ждёт остановки служб, поэтому колонка не успевает договорить.
pub fn reboot_action() -> Action {
    Action {
        id: REBOOT_ID.into(),
        title: "🔄 Reboot".into(),
        cmd: "sync; reboot -f 2>/dev/null || reboot".into(),
        desc: "Перезагрузка колонки. Голосом: «Алиса, ребут» (если голосовые триггеры включены)".into(),
        voice: vec!["ребут".into(), "reboot".into()],
        silence: true,
        confirm: true,
        enabled: false,
        file: String::new(),
        version: String::new(),
        author: String::new(),
        cfg: Vec::new(),
    }
}

fn plain(id: &str, title: &str, cmd: &str, desc: &str) -> Action {
    Action { id: id.into(), title: title.into(), cmd: cmd.into(), desc: desc.into(), voice: vec![], silence: false, confirm: false, enabled: true, file: String::new(), version: String::new(), author: String::new(), cfg: Vec::new() }
}

/// Пять функций набора Python-версии (id и команда). У них уже есть свои кнопки в меню, поэтому в «Мои функции» им делать нечего.
const LEGACY: [(&str, &str); 5] = [
    ("act_rainbow", "sh /bkupgrade/data/opt/rgb_effects.sh rainbow 0.05"),
    ("act_police", "sh /bkupgrade/data/opt/rgb_effects.sh police 0.08"),
    ("act_clean_ram", "sync; echo 3 > /proc/sys/vm/drop_caches; free -m"),
    ("act_fastfetch", "/usr/bin/fastfetch 2>/dev/null || /bkupgrade/data/opt/fastfetch 2>/dev/null || uname -a; uptime; free -m"),
    ("act_ping", "ping -c 3 8.8.8.8"),
];

/// Набор по умолчанию: только скрипт Reboot, и он выключен. Остальное добавляет пользователь.
pub fn defaults() -> Vec<Action> {
    vec![reboot_action()]
}

fn cfg_from_json(x: &serde_json::Value) -> Option<CfgField> {
    let s = |k: &str| x.get(k).and_then(|v| v.as_str()).map(str::to_string);
    Some(CfgField { key: s("key")?, kind: CfgKind::from_key(&s("kind").unwrap_or_default()), default: s("default").unwrap_or_default(), doc: s("doc").unwrap_or_default(), value: s("value") })
}

fn cfg_to_json(f: &CfgField) -> serde_json::Value {
    let mut o = serde_json::json!({ "key": f.key, "kind": f.kind.key(), "default": f.default, "doc": f.doc });
    if let Some(v) = &f.value {
        o["value"] = serde_json::json!(v);
    }
    o
}

#[derive(Clone)]
pub struct ActionsFile {
    path: PathBuf,
}

impl ActionsFile {
    pub fn new(path: PathBuf) -> ActionsFile {
        ActionsFile { path }
    }

    /// Нет файла: набор по умолчанию (он же записывается). Битый файл не затирается, работаем с набором по умолчанию в памяти.
    pub fn load(&self) -> Vec<Action> {
        let Ok(b) = fs::read(&self.path) else {
            let d = defaults();
            let _ = self.save(&d);
            return d;
        };
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(&b) else { return defaults() };
        let Some(a) = v.as_array() else { return defaults() };
        a.iter()
            .filter_map(|x| {
                let s = |k: &str| x.get(k).and_then(|v| v.as_str()).map(str::to_string);
                Some(Action {
                    id: s("id")?,
                    title: s("title")?,
                    cmd: s("cmd")?,
                    desc: s("desc").unwrap_or_default(),
                    voice: x.get("voice").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|w| w.as_str()).map(norm_word).filter(|w| !w.is_empty()).collect()).unwrap_or_default(),
                    silence: x.get("silence").and_then(|v| v.as_bool()).unwrap_or(false),
                    confirm: x.get("confirm").and_then(|v| v.as_bool()).unwrap_or(false),
                    enabled: x.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true),
                    file: s("file").unwrap_or_default(),
                    version: s("version").unwrap_or_default(),
                    author: s("author").unwrap_or_default(),
                    cfg: x.get("cfg").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(cfg_from_json).collect()).unwrap_or_default(),
                })
            })
            .collect()
    }

    pub(crate) fn save(&self, list: &[Action]) -> io::Result<()> {
        let v: Vec<serde_json::Value> = list
            .iter()
            .map(|a| {
                let mut o = serde_json::json!({ "id": a.id, "title": a.title, "cmd": a.cmd, "desc": a.desc });
                if !a.voice.is_empty() {
                    o["voice"] = serde_json::json!(a.voice);
                }
                if a.silence {
                    o["silence"] = serde_json::json!(true);
                }
                if a.confirm {
                    o["confirm"] = serde_json::json!(true);
                }
                if !a.enabled {
                    o["enabled"] = serde_json::json!(false);
                }
                for (k, v) in [("file", &a.file), ("version", &a.version), ("author", &a.author)] {
                    if !v.is_empty() {
                        o[k] = serde_json::json!(v);
                    }
                }
                if !a.cfg.is_empty() {
                    o["cfg"] = a.cfg.iter().map(cfg_to_json).collect();
                }
                o
            })
            .collect();
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_string_pretty(&v).map_err(io::Error::other)?)?;
        fs::rename(&tmp, &self.path)
    }

    pub fn get(&self, id: &str) -> Option<Action> {
        self.load().into_iter().find(|a| a.id == id)
    }

    /// Убрать из файла прежний набор Python-версии. Функция, команду которой владелец поменял, остаётся: это уже его функция.
    /// Возвращает, сколько записей убрано.
    pub fn purge_legacy(&self) -> usize {
        let mut l = self.load();
        let before = l.len();
        l.retain(|a| !LEGACY.iter().any(|(id, cmd)| a.id == *id && a.cmd == *cmd));
        let gone = before - l.len();
        if gone > 0 {
            let _ = self.save(&l);
        }
        gone
    }

    /// Файл Python-версии мог быть без Reboot: добавляется один раз (`done` = уже добавляли, хоть и могли потом удалить).
    pub fn ensure_reboot(&self, done: bool) -> bool {
        if done {
            return false;
        }
        let mut l = self.load();
        if !l.iter().any(|a| a.id == REBOOT_ID) {
            l.push(reboot_action());
            let _ = self.save(&l);
        }
        true
    }

    pub fn add(&self, title: &str, cmd: &str) -> Option<String> {
        let (t, c) = (title.trim(), cmd.trim());
        if t.is_empty() || c.is_empty() || t.chars().count() > 40 {
            return None;
        }
        let mut l = self.load();
        let mut n = crate::settings::unix_secs();
        while l.iter().any(|a| a.id == format!("act_{n}")) {
            n += 1;
        }
        let id = format!("act_{n}");
        l.push(plain(&id, t, c, ""));
        self.save(&l).ok()?;
        Some(id)
    }

    pub fn remove(&self, id: &str) -> bool {
        let mut l = self.load();
        let before = l.len();
        l.retain(|a| a.id != id);
        let changed = l.len() != before;
        if changed {
            let _ = self.save(&l);
        }
        changed
    }

    pub fn update(&self, id: &str, f: impl FnOnce(&mut Action)) -> bool {
        let mut l = self.load();
        let Some(a) = l.iter_mut().find(|a| a.id == id) else { return false };
        f(a);
        self.save(&l).is_ok()
    }

    /// Добавляет загруженный модуль или обновляет уже добавленный из того же файла: название, версия, описание и схема конфига
    /// берутся из шапки, а включение, слова, глушение, вопрос и выбранные значения конфига остаются как настроил пользователь.
    pub fn install(&self, file: &str, cmd: &str, meta: &ModMeta, fallback_title: &str) -> Option<Installed> {
        const HEROKU_NOTE: &str = "⚠️ Модуль для Heroku: на колонке он не запустится (нужен рантайм Heroku), бот прочитал только название, версию и описание.";
        let title: String = if meta.name.is_empty() { fallback_title.trim().chars().take(40).collect() } else { meta.name.clone() };
        if title.is_empty() || file.is_empty() || cmd.trim().is_empty() {
            return None;
        }
        let desc = if meta.heroku { [meta.desc.as_str(), HEROKU_NOTE].iter().filter(|p| !p.is_empty()).copied().collect::<Vec<_>>().join("\n\n") } else { meta.desc.clone() };
        let mut l = self.load();
        let old = l.iter().position(|a| a.file == file);
        let cfg_for = |prev: &[CfgField]| -> Vec<CfgField> {
            meta.cfg.iter().cloned().map(|mut f| {
                f.value = prev.iter().find(|p| p.key == f.key && p.kind == f.kind).and_then(|p| p.value.clone());
                f
            }).collect()
        };
        let out = if let Some(i) = old {
            let a = &mut l[i];
            let from = a.version.clone();
            a.title = title;
            a.version = meta.version.clone();
            a.author = meta.author.clone();
            a.desc = desc;
            a.cmd = cmd.to_string();
            a.cfg = cfg_for(&a.cfg);
            Installed { id: a.id.clone(), updated_from: Some(from) }
        } else {
            let mut n = crate::settings::unix_secs();
            while l.iter().any(|a| a.id == format!("act_{n}")) {
                n += 1;
            }
            let id = format!("act_{n}");
            let mut a = plain(&id, &title, cmd, &desc);
            a.file = file.to_string();
            a.version = meta.version.clone();
            a.author = meta.author.clone();
            a.voice = meta.words.clone();
            a.silence = meta.silence.unwrap_or(false);
            a.confirm = meta.confirm.unwrap_or(false);
            a.enabled = !meta.heroku;
            a.cfg = cfg_for(&[]);
            l.push(a);
            Installed { id, updated_from: None }
        };
        self.save(&l).ok()?;
        Some(out)
    }

    /// Новое значение поля конфига: `Ok(None)`, если значение сброшено на умолчание.
    pub fn cfg_set(&self, id: &str, idx: usize, text: &str) -> Result<Option<String>, String> {
        let mut l = self.load();
        let f = l.iter_mut().find(|a| a.id == id).and_then(|a| a.cfg.get_mut(idx)).ok_or("такого параметра уже нет")?;
        let v = f.parse_input(text)?;
        f.value = v.clone();
        self.save(&l).map_err(|_| "не удалось сохранить".to_string())?;
        Ok(v)
    }

    /// Переключатель `bool`: возвращает новое состояние.
    pub fn cfg_toggle(&self, id: &str, idx: usize) -> Option<bool> {
        let mut l = self.load();
        let f = l.iter_mut().find(|a| a.id == id).and_then(|a| a.cfg.get_mut(idx)).filter(|f| f.kind == CfgKind::Bool)?;
        let on = f.effective() != "1";
        f.value = Some(modmeta::bool_val(on));
        self.save(&l).ok()?;
        Some(on)
    }

    /// Все значения конфига обратно на умолчания.
    pub fn cfg_reset(&self, id: &str) -> bool {
        self.update(id, |a| a.cfg.iter_mut().for_each(|f| f.value = None))
    }

    /// Слова из ввода «ребут, reboot» в нормализованный вид без повторов.
    pub fn parse_words(text: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for w in text.split([',', ';', '\n']).map(norm_word).filter(|w| !w.is_empty() && w.chars().count() <= 40) {
            if !out.contains(&w) {
                out.push(w);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(tag: &str) -> ActionsFile {
        let d = std::env::temp_dir().join(format!("zact-{tag}-{}", std::process::id()));
        let _ = fs::create_dir_all(&d);
        let _ = fs::remove_file(d.join("custom_actions.json"));
        ActionsFile::new(d.join("custom_actions.json"))
    }

    #[test]
    fn first_run_creates_defaults_with_reboot() {
        let f = file("def");
        let l = f.load();
        assert_eq!(l.len(), 1, "в наборе по умолчанию только Reboot");
        let r = l.iter().find(|a| a.id == REBOOT_ID).unwrap();
        assert!(r.silence && r.confirm && !r.enabled && r.voice == vec!["ребут", "reboot"] && r.cmd.starts_with("sync; reboot"));
        assert!(f.path.exists(), "набор записан на диск");
    }

    #[test]
    fn python_file_is_read_and_reboot_added_once() {
        let f = file("py");
        fs::write(&f.path, r#"[{"id":"act_x","title":"X","cmd":"echo 1","desc":"d"}]"#).unwrap();
        let l = f.load();
        assert_eq!(l.len(), 1);
        assert!(l[0].voice.is_empty() && !l[0].silence && l[0].enabled, "модули из файла Python включены");
        assert!(f.ensure_reboot(false));
        assert_eq!(f.load().len(), 2);
        assert!(!f.get(REBOOT_ID).unwrap().enabled, "Reboot добавляется выключенным");
        assert!(f.remove(REBOOT_ID));
        assert!(!f.ensure_reboot(true), "уже добавляли: удалённый Reboot не возвращается");
        assert_eq!(f.load().len(), 1);
    }

    #[test]
    fn python_default_set_is_purged_but_edited_and_own_stay() {
        let f = file("legacy");
        let mut raw: Vec<serde_json::Value> = LEGACY.iter().map(|(id, cmd)| serde_json::json!({"id": id, "title": "t", "cmd": cmd, "desc": ""})).collect();
        raw[4]["cmd"] = serde_json::json!("ping -c 1 1.1.1.1"); // владелец поменял команду
        raw.push(serde_json::json!({"id": "act_mine", "title": "Моя", "cmd": "echo 1", "desc": ""}));
        fs::write(&f.path, serde_json::to_string(&raw).unwrap()).unwrap();
        assert_eq!(f.purge_legacy(), 4);
        let ids: Vec<String> = f.load().into_iter().map(|a| a.id).collect();
        assert_eq!(ids, vec!["act_ping", "act_mine"]);
        assert_eq!(f.purge_legacy(), 0, "повторно ничего не трогает");
    }

    #[test]
    fn add_update_remove_and_words() {
        let f = file("crud");
        let id = f.add("  Мой  ", " echo hi ").unwrap();
        let a = f.get(&id).unwrap();
        assert_eq!((a.title.as_str(), a.cmd.as_str()), ("Мой", "echo hi"));
        assert!(f.add("", "x").is_none() && f.add("x", "  ").is_none());
        assert!(f.update(&id, |a| {
            a.voice = ActionsFile::parse_words("Свет, свет!, СВЕТ вкл");
            a.silence = true;
            a.enabled = false;
        }));
        let a = f.get(&id).unwrap();
        assert_eq!(a.voice, vec!["свет", "свет вкл"]);
        assert!(a.silence && !a.enabled);
        let raw = fs::read_to_string(&f.path).unwrap();
        assert!(raw.contains("\"voice\"") && raw.contains("\"id\": \"act_"));
        assert!(f.remove(&id) && !f.remove(&id));
    }

    #[test]
    fn broken_file_is_not_overwritten() {
        let f = file("bad");
        fs::write(&f.path, "{не json").unwrap();
        assert_eq!(f.load().len(), 1);
        assert_eq!(fs::read_to_string(&f.path).unwrap(), "{не json");
    }

    fn meta() -> ModMeta {
        modmeta::parse("# meta name: Роутер\n# meta version: 1.0.0\n# meta developer: @me\n# meta description: Ребут роутера\n# meta words: ребут роутера\n# meta confirm: yes\n# cfg IP | text | 192.168.0.1 | IP\n# cfg PASS | secret | | Пароль\n# cfg FAST | bool | no | Быстро\n")
    }

    #[test]
    fn install_takes_everything_from_header() {
        let f = file("inst");
        let r = f.install("/o/router.sh", "sh '/o/router.sh'", &meta(), "router.sh").unwrap();
        assert_eq!(r.updated_from, None);
        let a = f.get(&r.id).unwrap();
        assert_eq!((a.title.as_str(), a.version.as_str(), a.author.as_str(), a.desc.as_str()), ("Роутер", "1.0.0", "@me", "Ребут роутера"));
        assert_eq!(a.voice, vec!["ребут роутера"]);
        assert!(a.confirm && !a.silence && a.enabled && a.cfg.len() == 3 && a.file == "/o/router.sh");
        let raw = fs::read_to_string(&f.path).unwrap();
        assert!(raw.contains("\"cfg\"") && raw.contains("\"version\""));
        assert_eq!(f.get(&r.id).unwrap(), a, "после записи и чтения то же самое");
    }

    #[test]
    fn install_without_header_uses_file_name() {
        let f = file("plain");
        let r = f.install("/o/x.sh", "sh '/o/x.sh'", &ModMeta::default(), "x.sh").unwrap();
        let a = f.get(&r.id).unwrap();
        assert_eq!((a.title.as_str(), a.version.as_str(), a.cfg.len()), ("x.sh", "", 0));
        assert_eq!(a.command(), a.cmd, "без конфига команда не меняется");
    }

    #[test]
    fn reupload_updates_in_place_and_keeps_settings() {
        let f = file("upd");
        let r = f.install("/o/router.sh", "sh '/o/router.sh'", &meta(), "router.sh").unwrap();
        f.update(&r.id, |a| {
            a.enabled = false;
            a.voice = vec!["свой триггер".into()];
        });
        f.cfg_set(&r.id, 0, "10.0.0.1").unwrap();
        f.cfg_set(&r.id, 1, "секрет").unwrap();
        let mut m2 = modmeta::parse("# meta name: Роутер 2\n# meta version: 1.1.0\n# cfg IP | text | 192.168.0.1 | IP\n# cfg PASS | int | 0 | теперь число\n# cfg NEW | bool | yes | новый\n");
        m2.words = vec!["другое".into()];
        let r2 = f.install("/o/router.sh", "sh '/o/router.sh'", &m2, "router.sh").unwrap();
        assert_eq!((r2.id.as_str(), r2.updated_from.as_deref()), (r.id.as_str(), Some("1.0.0")));
        assert_eq!(f.load().iter().filter(|a| a.file == "/o/router.sh").count(), 1, "копия не создаётся");
        let a = f.get(&r.id).unwrap();
        assert_eq!((a.title.as_str(), a.version.as_str()), ("Роутер 2", "1.1.0"));
        assert!(!a.enabled && a.voice == vec!["свой триггер"], "настройки пользователя целы");
        assert_eq!(a.cfg[0].value.as_deref(), Some("10.0.0.1"), "значение сохранилось");
        assert_eq!(a.cfg[1].value, None, "тип поля сменился: старое значение не подходит");
        assert_eq!(a.cfg[2].value, None);
    }

    #[test]
    fn heroku_module_is_added_off_with_a_warning() {
        let f = file("hk");
        let m = modmeta::parse(include_str!("../tests/fixtures/heroku_module.py"));
        let r = f.install("/o/YouTube-DLD.py", "python3 '/o/YouTube-DLD.py'", &m, "YouTube-DLD.py").unwrap();
        let a = f.get(&r.id).unwrap();
        assert_eq!((a.title.as_str(), a.version.as_str()), ("YouTube-DLD", "3.5.6"));
        assert!(!a.enabled && a.desc.contains("Heroku") && a.desc.starts_with("Помогает"));
    }

    #[test]
    fn command_exports_config_safely() {
        let f = file("cmd");
        let r = f.install("/o/router.sh", "sh '/o/router.sh'", &meta(), "router.sh").unwrap();
        assert_eq!(f.get(&r.id).unwrap().command(), "export CFG_IP='192.168.0.1' CFG_PASS='' CFG_FAST='0'; sh '/o/router.sh'");
        f.cfg_set(&r.id, 1, "a'b; reboot $(id)").unwrap();
        assert_eq!(f.cfg_toggle(&r.id, 2), Some(true));
        assert_eq!(f.cfg_toggle(&r.id, 0), None, "переключается только bool");
        let c = f.get(&r.id).unwrap().command();
        assert!(c.contains("CFG_PASS='a'\\''b; reboot $(id)'") && c.contains("CFG_FAST='1'"), "{c}");
        assert!(f.cfg_set(&r.id, 5, "x").is_err() && f.cfg_set("нет", 0, "x").is_err());
        assert_eq!(f.cfg_set(&r.id, 1, "-"), Ok(None));
        assert!(f.cfg_reset(&r.id));
        assert!(f.get(&r.id).unwrap().cfg.iter().all(|f| f.value.is_none()));
    }
}
