//! «Мои функции»: скрипты и команды на колонке: запуск кнопкой, настройка, голосовые триггеры.
use crate::log::log;
use crate::ctx::{ack, alert, Ctx, Mode, Screen};
use crate::features::voice;
use crate::fmt::md;
use crate::menu;
use zstate::modmeta::CfgKind;
use zstate::roles::ModPerm;
use grammers_client::session::types::PeerRef;
use grammers_client::update::CallbackQuery;
use std::sync::Arc;
use zstate::actions::ActionsFile;

const MAX_SCRIPT: usize = 2 * 1024 * 1024;
const SCRIPTS_SUBDIR: &str = "custom_scripts";
/// Шаблон модуля: уходит в чат по ссылке «тут» в подсказке загрузки.
const EXAMPLE: &str = include_str!("../../scripts/module_example.sh");

/// Как запускать загруженный файл: `.py` через python3, `.sh` через sh, остальное как программу.
fn run_cmd_for(path: &str) -> String {
    let lower = path.to_lowercase();
    if lower.ends_with(".py") {
        format!("python3 '{path}'")
    } else if lower.ends_with(".sh") {
        format!("sh '{path}'")
    } else {
        format!("'{path}'")
    }
}

/// Имя файла без путей и опасных символов, не длиннее 60.
fn safe_script_name(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let cleaned: String = base.chars().map(|c| if c.is_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '_' }).collect();
    let cleaned = cleaned.trim_start_matches('.').chars().take(60).collect::<String>();
    if cleaned.is_empty() {
        "script".to_string()
    } else {
        cleaned
    }
}

impl Ctx {
    /// Файл-скрипт, присланный пользователем: сохраняется в `custom_scripts`, получает права на запуск.
    pub async fn receive_script(self: &Arc<Self>, m: &grammers_client::message::Message, peer: PeerRef, user: i64, name: &str, size: usize) {
        self.set_mode(user, None);
        let fail = |t: &str| Screen::Note(format!("❌ {t}"));
        if size > MAX_SCRIPT {
            self.show(peer, user, None, fail("Файл больше 2 МБ.")).await;
            return;
        }
        let dir = format!("{}/{SCRIPTS_SUBDIR}", zstation::system::opt_dir());
        let dest = format!("{dir}/{}", safe_script_name(name));
        let local = std::env::temp_dir().join(format!("zbot_script_{user}.bin"));
        if m.download_media(&local).await.is_err() {
            self.show(peer, user, None, fail("Не удалось скачать файл из Telegram.")).await;
            return;
        }
        let size = std::fs::metadata(&local).map(|m| m.len() as usize).unwrap_or(size);
        let meta = zstate::modmeta::parse(&std::fs::read(&local).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default());
        let _ = zstation::target::mkdir_p(&dir);
        let stored = zstation::target::push(&local, &dest);
        let _ = std::fs::remove_file(&local);
        if !stored {
            self.show(peer, user, None, fail("Не удалось сохранить скрипт на колонке.")).await;
            return;
        }
        let _ = zstation::shell::run_sh(&format!("chmod 755 '{dest}'"), 5).await;
        crate::log::log(&format!("Скрипт загружен пользователем {user}: {dest}"));
        let known = self.actions.load().into_iter().find(|a| a.file == dest).map(|a| a.version);
        self.set_pending(user, &dest);
        self.show(peer, user, None, Screen::UploadDone(dest, size, meta, known)).await;
    }

    /// Шаблон модуля файлом в чат (ссылка «тут» и кнопка в подсказке загрузки).
    pub(crate) async fn send_module_example(&self, peer: PeerRef) {
        let p = std::env::temp_dir().join("module_example.sh");
        if std::fs::write(&p, EXAMPLE).is_err() {
            log("шаблон модуля: не удалось записать временный файл");
            return;
        }
        match self.client.upload_file(&p).await {
            Ok(up) => {
                match self.client.send_message(peer, md(menu::EXAMPLE_CAPTION).file(up)).await {
                    Ok(_) => {
                        let _ = self.client.send_message(peer, md(menu::EXAMPLE_HELP)).await;
                    }
                    Err(e) => log(&format!("шаблон модуля: отправка не удалась: {e}")),
                }
            }
            Err(e) => log(&format!("шаблон модуля: загрузка в Telegram не удалась: {e}")),
        }
        let _ = std::fs::remove_file(&p);
    }

    /// Текст запроса значения для параметра, выбранного в конфиге (`id:номер` лежит в pending).
    pub(crate) fn cfg_prompt(&self, user: i64) -> String {
        let pend = self.peek_pending(user);
        let found = pend.rsplit_once(':').and_then(|(id, i)| {
            let a = self.actions.get(id)?;
            let f = a.cfg.get(i.parse::<usize>().ok()?)?.clone();
            Some((a.title, f))
        });
        match found {
            Some((t, f)) => menu::cust_cfg_prompt(&t, &f),
            None => "⚠️ Параметр не найден. Вернитесь назад и выберите его заново.\n\n*(Отправьте /cancel для отмены)*".to_string(),
        }
    }

    async fn cfg_tap(self: &Arc<Self>, q: &CallbackQuery, peer: PeerRef, user: i64, mid: Option<i32>, id: String, idx: usize) {
        let Some(f) = self.actions.get(&id).and_then(|a| a.cfg.get(idx).cloned()) else {
            alert(q, "Такого параметра уже нет").await;
            return;
        };
        if f.kind == CfgKind::Bool {
            let on = self.actions.cfg_toggle(&id, idx).unwrap_or(false);
            ack(q, if on { "✅ Включено" } else { "⬜ Выключено" }).await;
            self.show(peer, user, mid, Screen::CustomCfg(id, None)).await;
        } else {
            ack(q, "").await;
            self.set_pending(user, &format!("{id}:{idx}"));
            self.show(peer, user, mid, Screen::Prompt(Mode::CustCfg)).await;
        }
    }

    /// Кнопки раздела. `true`, если кнопка обработана здесь.
    pub async fn on_custom_callback(self: &Arc<Self>, q: &CallbackQuery, peer: PeerRef, user: i64, mid: Option<i32>, data: &str) -> bool {
        let id_of = |prefix: &str| data.strip_prefix(prefix).map(str::to_string);
        if data == "menu_custom_actions" {
            ack(q, "").await;
            self.show(peer, user, mid, Screen::Custom(None)).await;
        } else if let Some(id) = id_of("exec_c:") {
            match self.actions.get(&id) {
                Some(a) if a.confirm => {
                    ack(q, "").await;
                    self.show(peer, user, mid, Screen::CustomConfirm(id)).await
                }
                Some(a) => self.run_action(q, peer, user, mid, &a).await,
                None => alert(q, "Такой функции уже нет").await,
            }
        } else if let Some(id) = id_of("exec_ok:") {
            match self.actions.get(&id) {
                Some(a) => self.run_action(q, peer, user, mid, &a).await,
                None => alert(q, "Такой функции уже нет").await,
            }
        } else if let Some(id) = id_of("cust_open:") {
            ack(q, "").await;
            self.show(peer, user, mid, Screen::CustomOpen(id, None)).await
        } else if data == "cust_add" {
            ack(q, "").await;
            self.show(peer, user, mid, Screen::Prompt(Mode::CustTitle)).await
        } else if data == "cust_voice" {
            let s = self.settings.update(|s| s.voice_enabled = !s.voice_enabled);
            log(&format!("Голосовые триггеры: {}", if s.voice_enabled { "включены" } else { "выключены" }));
            ack(q, if s.voice_enabled { "🟢 Голосовые триггеры включены" } else { "🔴 Голосовые триггеры выключены" }).await;
            let note = (s.voice_enabled && voice::log_path().is_none()).then(|| "⚠️ Журнал колонки `maind.log` не найден: распознанные фразы читать неоткуда.".to_string());
            self.show(peer, user, mid, Screen::Custom(note)).await
        } else if let Some(id) = id_of("cust_vw:") {
            ack(q, "").await;
            self.set_pending(user, &id);
            self.show(peer, user, mid, Screen::Prompt(Mode::CustWords)).await
        } else if let Some(id) = id_of("cust_cmd:") {
            ack(q, "").await;
            self.set_pending(user, &id);
            self.show(peer, user, mid, Screen::Prompt(Mode::CustEditCmd)).await
        } else if let Some(id) = id_of("cust_sil:").or_else(|| id_of("cust_conf:")) {
            let silence = data.starts_with("cust_sil:");
            self.actions.update(&id, |a| if silence { a.silence = !a.silence } else { a.confirm = !a.confirm });
            ack(q, "✅ Сохранено").await;
            self.show(peer, user, mid, Screen::CustomOpen(id, None)).await
        } else if let Some(id) = id_of("cust_en:") {
            let on = self.actions.get(&id).map(|a| !a.enabled).unwrap_or(false);
            self.actions.update(&id, |a| a.enabled = on);
            ack(q, if on { "🟢 Модуль включён" } else { "⚪ Модуль выключен" }).await;
            self.show(peer, user, mid, Screen::CustomOpen(id, None)).await
        } else if data == "action_upload_script" {
            ack(q, "").await;
            self.show(peer, user, mid, Screen::Prompt(Mode::ScriptUpload)).await
        } else if data == "up_run" || data == "up_add" {
            let path = self.peek_pending(user);
            if path.is_empty() {
                alert(q, "Файл уже не выбран: загрузите скрипт заново").await;
            } else if data == "up_run" {
                ack(q, "⏳ Выполнение команды...").await;
                let cmd = run_cmd_for(&path);
                self.run_to_out(peer, user, mid, path.rsplit('/').next().unwrap_or(&path), &cmd).await
            } else if self.actions.load().iter().any(|a| a.file == path && !self.can_mod(user, &a.id, ModPerm::Cfg)) {
                alert(q, "⛔ Обновлять этот модуль вам нельзя").await;
            } else {
                let fallback = path.rsplit('/').next().unwrap_or(&path).to_string();
                let meta = zstate::modmeta::parse(&zstation::target::read_to_string(&path).unwrap_or_default());
                match self.actions.install(&path, &run_cmd_for(&path), &meta, &fallback) {
                    Some(i) => {
                        let title = self.actions.get(&i.id).map(|a| menu::esc(&a.title)).unwrap_or(fallback);
                        let note = match i.updated_from {
                            Some(v) if !v.is_empty() && !meta.version.is_empty() && v != meta.version => format!("🔄 Модуль «{title}» обновлён: {v} → {}. Настройки сохранены.", meta.version),
                            Some(_) => format!("🔄 Модуль «{title}» обновлён. Настройки сохранены."),
                            None => format!("✅ Модуль «{title}» добавлен."),
                        };
                        ack(q, "✅ Готово").await;
                        if self.can_mod(user, &i.id, ModPerm::Cfg) {
                            self.show(peer, user, mid, Screen::CustomOpen(i.id, Some(note))).await
                        } else {
                            self.show(peer, user, mid, Screen::Custom(Some(note))).await
                        }
                    }
                    None => {
                        ack(q, "").await;
                        self.show(peer, user, mid, Screen::Custom(Some("⚠️ Не удалось добавить модуль.".to_string()))).await
                    }
                }
            }
        } else if let Some(id) = id_of("cust_cfg:") {
            ack(q, "").await;
            self.show(peer, user, mid, Screen::CustomCfg(id, None)).await
        } else if let Some(rest) = id_of("cust_cf:") {
            match rest.rsplit_once(':').and_then(|(id, i)| Some((id.to_string(), i.parse::<usize>().ok()?))) {
                Some((id, idx)) => self.cfg_tap(q, peer, user, mid, id, idx).await,
                None => alert(q, "Параметр не найден").await,
            }
        } else if let Some(id) = id_of("cust_rst:") {
            let ok = self.actions.cfg_reset(&id);
            ack(q, if ok { "♻️ Сброшено" } else { "Модуля уже нет" }).await;
            self.show(peer, user, mid, Screen::CustomCfg(id, ok.then(|| "♻️ Значения сброшены на умолчания.".to_string()))).await
        } else if data == "cust_example" {
            ack(q, "📄 Отправляю шаблон...").await;
            self.send_module_example(peer).await
        } else if let Some(id) = id_of("cust_del:") {
            let gone = self.actions.remove(&id);
            if gone {
                self.roles.forget_mod(&id);
            }
            ack(q, if gone { "🗑️ Удалено" } else { "Уже удалено" }).await;
            self.show(peer, user, mid, Screen::Custom(gone.then(|| "🗑️ Функция удалена.".to_string()))).await
        } else {
            return false;
        }
        true
    }

    async fn run_action(self: &Arc<Self>, q: &CallbackQuery, peer: PeerRef, user: i64, mid: Option<i32>, a: &zstate::actions::Action) {
        if !a.enabled {
            alert(q, "Модуль выключен: включите его в настройках (⚙️)").await;
            return;
        }
        log(&format!("Запуск «{}» пользователем {user}", a.title));
        if a.cmd.contains("reboot") {
            ack(q, "🔄 Перезагрузка...").await;
            self.show(peer, user, mid, Screen::Note("🔄 **Команда отправлена на Станцию.**\n\nБот поднимется сам через 1-2 минуты. После этого нажмите /start.".into())).await;
        } else {
            ack(q, "⏳ Выполнение команды...").await;
        }
        self.run_to_out(peer, user, mid, &a.title, &a.command()).await
    }

    /// Ввод для шагов «Мои функции». `false`, если режим не отсюда.
    pub async fn on_custom_input(self: &Arc<Self>, peer: PeerRef, user: i64, mode: Mode, text: &str) -> bool {
        match mode {
            Mode::CustTitle => {
                let title = text.trim();
                if title.is_empty() || title.chars().count() > 40 {
                    self.show(peer, user, None, Screen::Note("⚠️ Название от 1 до 40 символов. Откройте «Мои функции» и начните заново.".into())).await;
                    self.set_mode(user, None);
                } else {
                    self.set_pending(user, title);
                    self.show(peer, user, None, Screen::Prompt(Mode::CustCmd)).await;
                }
            }
            Mode::CustCmd => {
                let title = self.take_pending(user).unwrap_or_default();
                self.set_mode(user, None);
                let note = match self.actions.add(&title, text) {
                    Some(_) => format!("✅ Функция «{title}» добавлена."),
                    None => "⚠️ Не удалось добавить: пустое название или команда.".to_string(),
                };
                self.show(peer, user, None, Screen::Custom(Some(note))).await;
            }
            Mode::CustEditCmd | Mode::CustWords | Mode::CustCfg if !self.can_mod(user, self.peek_pending(user).split(':').next().unwrap_or_default(), ModPerm::Cfg) => {
                self.set_mode(user, None);
                self.take_pending(user);
                self.show(peer, user, None, Screen::Note("⛔ Настраивать этот модуль вам нельзя.".into())).await;
            }
            Mode::CustEditCmd => {
                let id = self.take_pending(user).unwrap_or_default();
                self.set_mode(user, None);
                let ok = !text.trim().is_empty() && self.actions.update(&id, |a| a.cmd = text.trim().to_string());
                let note = if ok { "✅ Команда сохранена.".to_string() } else { "⚠️ Не удалось сохранить команду.".to_string() };
                self.show(peer, user, None, Screen::CustomOpen(id, Some(note))).await;
            }
            Mode::CustWords => {
                let id = self.take_pending(user).unwrap_or_default();
                self.set_mode(user, None);
                let words = if text.trim() == "-" { Vec::new() } else { ActionsFile::parse_words(text) };
                let ok = self.actions.update(&id, |a| a.voice = words.clone());
                let note = match (ok, words.is_empty()) {
                    (false, _) => "⚠️ Не удалось сохранить.".to_string(),
                    (true, true) => "✅ Триггеры убраны.".to_string(),
                    (true, false) => format!("✅ Слова сохранены: {}", words.iter().map(|w| format!("`{w}`")).collect::<Vec<_>>().join(", ")),
                };
                self.show(peer, user, None, Screen::CustomOpen(id, Some(note))).await;
            }
            Mode::CustCfg => {
                let pend = self.take_pending(user).unwrap_or_default();
                self.set_mode(user, None);
                let (id, idx) = pend.rsplit_once(':').map(|(a, b)| (a.to_string(), b.parse::<usize>().unwrap_or(usize::MAX))).unwrap_or_default();
                let note = match self.actions.cfg_set(&id, idx, text) {
                    Ok(_) => match self.actions.get(&id).and_then(|a| a.cfg.get(idx).cloned()) {
                        Some(f) => format!("✅ `{}`: `{}`", f.key, f.shown().replace('`', "'")),
                        None => "✅ Сохранено.".to_string(),
                    },
                    Err(e) => format!("⚠️ {}. Значение не изменено.", menu::esc(&e)),
                };
                self.show(peer, user, None, Screen::CustomCfg(id, Some(note))).await;
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_names_and_commands() {
        assert_eq!(safe_script_name("../../etc/pass wd.sh"), "pass_wd.sh");
        assert_eq!(safe_script_name(".hidden"), "hidden");
        assert_eq!(safe_script_name("мой скрипт.sh"), "мой_скрипт.sh");
        assert_eq!(safe_script_name("///"), "script");
        assert_eq!(safe_script_name(&"a".repeat(100)).len(), 60);
        assert_eq!(run_cmd_for("/x/a.sh"), "sh '/x/a.sh'");
        assert_eq!(run_cmd_for("/x/a.PY"), "python3 '/x/a.PY'");
        assert_eq!(run_cmd_for("/x/tool"), "'/x/tool'");
    }

    #[test]
    fn example_template_works_end_to_end() {
        use zstate::actions::ActionsFile;
        let d = std::env::temp_dir().join(format!("zexample-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let script = d.join("module_example.sh");
        std::fs::write(&script, EXAMPLE).unwrap();
        assert!(!EXAMPLE.contains('\r') && EXAMPLE.starts_with("#!/bin/sh"));
        assert!(EXAMPLE.lines().filter(|l| l.starts_with('#') && !l.starts_with("#!") && !l.starts_with("# meta ") && !l.starts_with("# cfg ")).count() == 0, "в шаблоне только шапка, без комментариев");
        assert!(std::process::Command::new("sh").arg("-n").arg(&script).status().unwrap().success());
        let meta = zstate::modmeta::parse(EXAMPLE);
        assert_eq!((meta.name.as_str(), meta.version.as_str(), meta.heroku), ("Шаблон модуля", "1.0.0", false));
        assert_eq!(meta.words, vec!["пример модуля"]);
        let keys: Vec<&str> = meta.cfg.iter().map(|f| f.key.as_str()).collect();
        assert_eq!(keys, vec!["GREETING", "REPEAT", "EXCLAIM", "TOKEN", "CHECK_URL"]);
        let f = ActionsFile::new(d.join("a.json"));
        let path = script.to_string_lossy().to_string();
        let id = f.install(&path, &run_cmd_for(&path), &meta, "module_example.sh").unwrap().id;
        let run = |f: &ActionsFile| {
            let out = std::process::Command::new("sh").arg("-c").arg(f.get(&id).unwrap().command()).output().unwrap();
            String::from_utf8_lossy(&out.stdout).to_string()
        };
        assert_eq!(run(&f), "Привет, колонка\nТокен не задан\n");
        f.cfg_set(&id, 0, "Всем 'привет' $(id)").unwrap();
        f.cfg_set(&id, 1, "2").unwrap();
        f.cfg_toggle(&id, 2);
        f.cfg_set(&id, 3, "secret").unwrap();
        assert_eq!(run(&f), "Всем 'привет' $(id)!\nВсем 'привет' $(id)!\nТокен задан (6 симв.)\n");
        let _ = std::fs::remove_dir_all(&d);
    }
}
