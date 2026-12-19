//! Роли и права. Владелец (`admin_id` из config.ini) может всё и настраивает права ролей;
//! «Админ» и «Пользователь» получают набор функций, который владелец включает и выключает кнопками.
//! Файл `roles.json` лежит рядом с `allowed_users.json` (тот остаётся списком обычных пользователей, формат прежний).
use crate::access::{norm_username, Access, Users};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    Owner,
    Admin,
    User,
}

impl Role {
    pub fn label(self) -> &'static str {
        match self {
            Role::Owner => "Владелец",
            Role::Admin => "Админ",
            Role::User => "Пользователь",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Role::Owner => "owner",
            Role::Admin => "admin",
            Role::User => "user",
        }
    }
    pub fn from_key(s: &str) -> Option<Role> {
        match s {
            "admin" => Some(Role::Admin),
            "user" => Some(Role::User),
            _ => None,
        }
    }
}

/// Функции, на которые раздаются права.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Perm {
    Volume,
    VolumeHigh,
    Rgb,
    Screen,
    Timer,
    Hardware,
    Net,
    Terminal,
    System,
    Reboot,
    Access,
    Custom,
    Siren,
    Media,
    Soundboard,
    History,
    AskAlice,
    Walkie,
    Listen,
    Tts,
    FakeBan,
}

impl Perm {
    pub const ALL: [Perm; 21] = [
        Perm::Volume,
        Perm::VolumeHigh,
        Perm::Rgb,
        Perm::Screen,
        Perm::Timer,
        Perm::Hardware,
        Perm::Net,
        Perm::Terminal,
        Perm::System,
        Perm::Reboot,
        Perm::Access,
        Perm::Custom,
        Perm::Siren,
        Perm::Media,
        Perm::Soundboard,
        Perm::History,
        Perm::AskAlice,
        Perm::Walkie,
        Perm::Listen,
        Perm::Tts,
        Perm::FakeBan,
    ];

    /// Права, существовавшие в 0.6.0 (старый формат roles.json хранил список включённых).
    pub(crate) const LEGACY: [Perm; 12] = [
        Perm::Volume,
        Perm::Rgb,
        Perm::Screen,
        Perm::Timer,
        Perm::Hardware,
        Perm::Net,
        Perm::Terminal,
        Perm::System,
        Perm::Reboot,
        Perm::Access,
        Perm::Custom,
        Perm::Siren,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Perm::Volume => "volume",
            Perm::VolumeHigh => "volume_high",
            Perm::Rgb => "rgb",
            Perm::Screen => "screen",
            Perm::Timer => "timer",
            Perm::Hardware => "hardware",
            Perm::Net => "net",
            Perm::Terminal => "terminal",
            Perm::System => "system",
            Perm::Reboot => "reboot",
            Perm::Access => "access",
            Perm::Custom => "custom",
            Perm::Siren => "siren",
            Perm::Media => "media",
            Perm::Soundboard => "soundboard",
            Perm::History => "history",
            Perm::AskAlice => "alice",
            Perm::Walkie => "walkie",
            Perm::Listen => "listen",
            Perm::Tts => "tts",
            Perm::FakeBan => "fakeban",
        }
    }

    pub fn from_key(s: &str) -> Option<Perm> {
        Perm::ALL.into_iter().find(|p| p.key() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            Perm::Volume => "🎚️ Громкость до 50%",
            Perm::VolumeHigh => "🔊 Громкость выше 50%",
            Perm::Rgb => "🌈 Подсветка",
            Perm::Screen => "⏰ Экран",
            Perm::Timer => "⏱️ Таймер и будильник",
            Perm::Hardware => "🩺 Диагностика железа",
            Perm::Net => "🌐 Проверка сети",
            Perm::Terminal => "💻 Терминал",
            Perm::System => "⚡ Система и статус",
            Perm::Reboot => "🔄 Перезагрузка колонки",
            Perm::Access => "👥 Доступ пользователей",
            Perm::Custom => "✨ Мои функции",
            Perm::Siren => "🚨 Громкая сирена",
            Perm::Media => "🎵 Плеер и Музыка",
            Perm::Soundboard => "🔊 Саундборд и Мемы",
            Perm::History => "💬 История диалогов",
            Perm::AskAlice => "🟣 Спросить у Алисы",
            Perm::Walkie => "🎙️ Голосовое на колонку",
            Perm::Listen => "👂 Прослушка",
            Perm::Tts => "🗣️ Сказать вслух (TTS)",
            Perm::FakeBan => "🚫 Фейковый бан",
        }
    }

    /// Права, которые админ не может выдать пользователю (и сам пользователь не получает по умолчанию): включить их может только владелец.
    pub fn owner_grants_only(self) -> bool {
        matches!(self, Perm::Siren | Perm::VolumeHigh | Perm::Listen | Perm::Media | Perm::Reboot | Perm::Terminal | Perm::Net | Perm::Hardware | Perm::System | Perm::Timer)
    }

    /// Что включено по умолчанию. Админ: всё. Пользователь: безопасные функции без терминала, системы и сирены.
    pub(crate) fn default_for(self, role: Role) -> bool {
        match role {
            Role::Owner | Role::Admin => true,
            Role::User => matches!(
                self,
                Perm::Volume | Perm::Rgb | Perm::Screen | Perm::Soundboard | Perm::AskAlice
            ),
        }
    }
}

/// Права на отдельный модуль из «Мои функции»: запускать и настраивать (всё, что за кнопкой ⚙️).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModPerm {
    Run,
    Cfg,
}

impl ModPerm {
    pub fn key(self) -> &'static str {
        match self {
            ModPerm::Run => "run",
            ModPerm::Cfg => "cfg",
        }
    }

    pub fn from_key(s: &str) -> Option<ModPerm> {
        match s {
            "run" => Some(ModPerm::Run),
            "cfg" => Some(ModPerm::Cfg),
            _ => None,
        }
    }
}

fn mod_key(id: &str, mp: ModPerm) -> String {
    format!("{id}:{}", mp.key())
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RolesFile {
    pub admins: Users,
    /// Явно заданные права: ключ -> включено. Чего нет, то по умолчанию (новые функции получают умолчание, а не «выключено»).
    pub admin_perms: BTreeMap<String, bool>,
    pub user_perms: BTreeMap<String, bool>,
    /// Права по модулям: `<id модуля>:run|cfg` -> включено. Чего нет: запускать можно, настраивать нельзя.
    pub admin_mods: BTreeMap<String, bool>,
    pub user_mods: BTreeMap<String, bool>,
}

pub struct Roles {
    path: PathBuf,
    owner: i64,
}

impl Roles {
    pub fn new(path: PathBuf, owner: i64) -> Roles {
        Roles { path, owner }
    }

    pub(crate) fn load(&self) -> RolesFile {
        let mut f = RolesFile::default();
        let Ok(b) = fs::read(&self.path) else { return f };
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(&b) else { return f };
        if let Some(a) = v.pointer("/admins/ids").and_then(|x| x.as_array()) {
            f.admins.ids = a.iter().filter_map(|x| x.as_i64()).collect();
        }
        if let Some(a) = v.pointer("/admins/usernames").and_then(|x| x.as_array()) {
            f.admins.usernames = a.iter().filter_map(|x| x.as_str()).map(norm_username).filter(|s| !s.is_empty()).collect();
        }
        // новый формат: {"user": {"volume": true}}; старый: {"user": ["volume", ...]} (список включённых из прежних 13 прав)
        let read = |p: &str| -> BTreeMap<String, bool> {
            let mut m = BTreeMap::new();
            match v.pointer(p) {
                Some(serde_json::Value::Object(o)) => {
                    for (k, x) in o {
                        if let Some(b) = x.as_bool() {
                            m.insert(k.clone(), b);
                        }
                    }
                }
                Some(serde_json::Value::Array(a)) => {
                    let on: Vec<&str> = a.iter().filter_map(|x| x.as_str()).collect();
                    for perm in Perm::LEGACY {
                        m.insert(perm.key().to_string(), on.contains(&perm.key()));
                    }
                }
                _ => {}
            }
            m
        };
        f.admin_perms = read("/perms/admin");
        f.user_perms = read("/perms/user");
        f.admin_mods = read("/modules/admin");
        f.user_mods = read("/modules/user");
        f
    }

    fn save(&self, f: &RolesFile) -> io::Result<()> {
        use serde::Serialize;
        use serde_json::ser::{PrettyFormatter, Serializer};
        let mut perms = serde_json::Map::new();
        perms.insert("admin".into(), serde_json::json!(f.admin_perms));
        perms.insert("user".into(), serde_json::json!(f.user_perms));
        let mods = serde_json::json!({ "admin": f.admin_mods, "user": f.user_mods });
        let v = serde_json::json!({ "admins": { "ids": f.admins.ids, "usernames": f.admins.usernames }, "perms": perms, "modules": mods });
        let mut buf = Vec::new();
        let mut ser = Serializer::with_formatter(&mut buf, PrettyFormatter::with_indent(b"    "));
        v.serialize(&mut ser).map_err(io::Error::other)?;
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, buf)?;
        fs::rename(&tmp, &self.path)
    }

    /// Роль человека. `None` = доступа нет. Админ определяется по id или @username (id запоминается).
    pub fn role_of(&self, access: &Access, id: i64, username: &str) -> Option<Role> {
        if self.owner != 0 && id == self.owner {
            return Some(Role::Owner);
        }
        let mut f = self.load();
        let clean = norm_username(username);
        let by_id = id != 0 && f.admins.ids.contains(&id);
        let by_name = !clean.is_empty() && f.admins.usernames.contains(&clean);
        if by_id || by_name {
            if by_name && !by_id && id != 0 {
                f.admins.ids.push(id);
                let _ = self.save(&f);
            }
            return Some(Role::Admin);
        }
        access.is_allowed(id, username).then_some(Role::User)
    }

    pub fn can(&self, role: Role, p: Perm) -> bool {
        if role == Role::Owner {
            return true;
        }
        if role == Role::User && p == Perm::Access {
            return false; // пользователи не добавляют людей и не меняют права, даже если файл прав так говорит
        }
        let f = self.load();
        let map = if role == Role::Admin { &f.admin_perms } else { &f.user_perms };
        let own = |q: Perm| map.get(q.key()).copied().unwrap_or_else(|| q.default_for(role));
        // «выше 50%» работает только при включённом «до 50%»; выбор «выше 50%» при этом не теряется
        own(p) && (p != Perm::VolumeHigh || own(Perm::Volume))
    }

    /// Что владелец выбрал для права сам, без учёта зависимостей (для показа кнопок).
    pub fn stored(&self, role: Role, p: Perm) -> bool {
        if role == Role::Owner {
            return true;
        }
        let f = self.load();
        let map = if role == Role::Admin { &f.admin_perms } else { &f.user_perms };
        map.get(p.key()).copied().unwrap_or_else(|| p.default_for(role))
    }

    /// Может ли `by` менять право `p` у роли `target`. Владелец: всё, кроме себя. Админ: только пользователям, и только то,
    /// что есть у него самого и что не оставлено одному владельцу. Пользователь: ничего.
    pub fn may_change(&self, by: Role, target: Role, p: Perm) -> bool {
        match by {
            Role::Owner => target != Role::Owner,
            Role::Admin => target == Role::User && p != Perm::Access && !p.owner_grants_only() && self.can(Role::Admin, p),
            Role::User => false,
        }
    }

    /// Включить или выключить право роли. Владелец не настраивается.
    pub fn set_perm(&self, role: Role, p: Perm, on: bool) -> bool {
        if role == Role::Owner {
            return false;
        }
        let mut f = self.load();
        let map = if role == Role::Admin { &mut f.admin_perms } else { &mut f.user_perms };
        map.insert(p.key().to_string(), on);
        self.save(&f).is_ok()
    }

    /// Может ли роль запускать или настраивать модуль. Без права «Мои функции» нет ничего; иначе явный выбор владельца, а без него запускать можно, настраивать нельзя.
    pub fn can_mod(&self, role: Role, id: &str, mp: ModPerm) -> bool {
        role == Role::Owner || (self.can(role, Perm::Custom) && self.stored_mod(role, id, mp))
    }

    /// Что выбрано для модуля без учёта права «Мои функции» (для показа кнопок).
    pub fn stored_mod(&self, role: Role, id: &str, mp: ModPerm) -> bool {
        if role == Role::Owner {
            return true;
        }
        let f = self.load();
        let map = if role == Role::Admin { &f.admin_mods } else { &f.user_mods };
        map.get(&mod_key(id, mp)).copied().unwrap_or(mp == ModPerm::Run)
    }

    /// Владелец меняет права модулей у любой роли, админ только у пользователей и только то, что есть у него самого.
    pub fn may_change_mod(&self, by: Role, target: Role, id: &str, mp: ModPerm) -> bool {
        match by {
            Role::Owner => target != Role::Owner,
            Role::Admin => target == Role::User && self.can_mod(Role::Admin, id, mp),
            Role::User => false,
        }
    }

    pub fn set_mod(&self, role: Role, id: &str, mp: ModPerm, on: bool) -> bool {
        if role == Role::Owner {
            return false;
        }
        let mut f = self.load();
        let map = if role == Role::Admin { &mut f.admin_mods } else { &mut f.user_mods };
        map.insert(mod_key(id, mp), on);
        self.save(&f).is_ok()
    }

    /// Модуль удалён: его права убираются, чтобы новый модуль с таким же id не унаследовал чужие.
    pub fn forget_mod(&self, id: &str) {
        let mut f = self.load();
        let prefix = format!("{id}:");
        let before = f.admin_mods.len() + f.user_mods.len();
        f.admin_mods.retain(|k, _| !k.starts_with(&prefix));
        f.user_mods.retain(|k, _| !k.starts_with(&prefix));
        if f.admin_mods.len() + f.user_mods.len() != before {
            let _ = self.save(&f);
        }
    }

    #[cfg(test)]
    pub fn path_for_test(&self) -> &std::path::Path {
        &self.path
    }

    pub fn admins(&self) -> Users {
        self.load().admins
    }

    pub fn add_admin_id(&self, id: i64) {
        let mut f = self.load();
        if id != self.owner && !f.admins.ids.contains(&id) {
            f.admins.ids.push(id);
            let _ = self.save(&f);
        }
    }

    pub fn add_admin_username(&self, name: &str) -> bool {
        let clean = norm_username(name);
        if clean.is_empty() {
            return false;
        }
        let mut f = self.load();
        if !f.admins.usernames.contains(&clean) {
            f.admins.usernames.push(clean);
            let _ = self.save(&f);
        }
        true
    }

    /// Снять админа по @username или ID. `true`, если что-то изменилось.
    pub fn remove_admin(&self, target: &str) -> bool {
        let t = norm_username(target);
        let mut f = self.load();
        let mut changed = false;
        if let Some(pos) = f.admins.usernames.iter().position(|x| *x == t) {
            f.admins.usernames.remove(pos);
            changed = true;
        }
        if let Ok(id) = t.parse::<i64>() {
            if let Some(pos) = f.admins.ids.iter().position(|x| *x == id) {
                f.admins.ids.remove(pos);
                changed = true;
            }
        }
        if changed {
            let _ = self.save(&f);
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(tag: &str) -> (Roles, Access) {
        let dir = std::env::temp_dir().join(format!("zroles-{tag}-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let _ = fs::remove_file(dir.join("roles.json"));
        let _ = fs::remove_file(dir.join("allowed_users.json"));
        (Roles::new(dir.join("roles.json"), 100), Access::new(dir.join("allowed_users.json"), 100))
    }

    #[test]
    fn owner_admin_user_and_stranger() {
        let (r, a) = setup("roles");
        a.add_id(7);
        r.add_admin_id(8);
        assert_eq!(r.role_of(&a, 100, ""), Some(Role::Owner));
        assert_eq!(r.role_of(&a, 8, ""), Some(Role::Admin));
        assert_eq!(r.role_of(&a, 7, ""), Some(Role::User));
        assert_eq!(r.role_of(&a, 9, "nobody"), None);
        assert!(!r.add_admin_username("  @ "));
        assert!(r.add_admin_username("@Boss"));
        assert_eq!(r.role_of(&a, 55, "BOSS"), Some(Role::Admin));
        assert!(r.admins().ids.contains(&55), "id запомнен по username");
        assert!(r.remove_admin("boss") && r.remove_admin("55"));
        assert_eq!(r.role_of(&a, 55, "boss"), None);
    }

    #[test]
    fn defaults_and_toggles() {
        let (r, _a) = setup("perms");
        assert!(r.can(Role::Owner, Perm::Siren));
        assert!(r.can(Role::Admin, Perm::Siren) && r.can(Role::Admin, Perm::Terminal));
        assert!(r.can(Role::User, Perm::Volume) && r.can(Role::User, Perm::Soundboard));
        for p in [Perm::Siren, Perm::Terminal, Perm::Reboot, Perm::System, Perm::Access, Perm::VolumeHigh, Perm::Custom, Perm::Listen, Perm::Walkie, Perm::Tts, Perm::History, Perm::FakeBan, Perm::Timer, Perm::Hardware, Perm::Net, Perm::Media] {
            assert!(!r.can(Role::User, p), "{p:?}");
        }
        assert!(r.set_perm(Role::User, Perm::Terminal, true));
        assert!(r.can(Role::User, Perm::Terminal) && r.can(Role::User, Perm::Volume), "остальное не затронуто");
        assert!(r.set_perm(Role::User, Perm::Volume, false));
        assert!(!r.can(Role::User, Perm::Volume));
        assert!(r.set_perm(Role::Admin, Perm::Siren, false));
        assert!(!r.can(Role::Admin, Perm::Siren) && r.can(Role::Admin, Perm::Terminal));
        assert!(!r.set_perm(Role::Owner, Perm::Siren, false));
        assert!(r.can(Role::Owner, Perm::Siren));
    }

    #[test]
    fn who_may_change_what() {
        let (r, _a) = setup("may");
        // владелец меняет всё, кроме себя
        assert!(r.may_change(Role::Owner, Role::Admin, Perm::Siren) && r.may_change(Role::Owner, Role::User, Perm::Terminal));
        assert!(!r.may_change(Role::Owner, Role::Owner, Perm::Siren));
        // админ: только пользователям, не себе и не админам
        assert!(!r.may_change(Role::Admin, Role::Admin, Perm::Volume));
        assert!(r.may_change(Role::Admin, Role::User, Perm::Volume) && r.may_change(Role::Admin, Role::User, Perm::Tts));
        // то, что оставлено владельцу, админ пользователю не выдаст
        for p in [Perm::Siren, Perm::VolumeHigh, Perm::Listen, Perm::Media, Perm::Reboot, Perm::Terminal, Perm::Net, Perm::Hardware, Perm::System, Perm::Timer] {
            assert!(!r.may_change(Role::Admin, Role::User, p), "{p:?}");
            assert!(r.may_change(Role::Owner, Role::User, p), "владелец может выдать {p:?}");
        }
        assert!(!r.may_change(Role::Admin, Role::User, Perm::Access), "добавлять людей пользователь не может никогда");
        // выше своих прав админ дать не может
        assert!(r.set_perm(Role::Admin, Perm::Tts, false));
        assert!(!r.may_change(Role::Admin, Role::User, Perm::Tts));
        // пользователь не меняет ничего и не получает «Доступ» даже из файла
        assert!(!r.may_change(Role::User, Role::User, Perm::Volume));
        assert!(r.set_perm(Role::User, Perm::Access, true));
        assert!(!r.can(Role::User, Perm::Access));
    }

    #[test]
    fn volume_high_follows_volume() {
        let (r, _a) = setup("vh");
        assert!(r.can(Role::Admin, Perm::VolumeHigh));
        assert!(r.set_perm(Role::Admin, Perm::Volume, false));
        assert!(!r.can(Role::Admin, Perm::VolumeHigh), "выключили «до 50%»: «выше 50%» выключилась сама");
        assert!(r.stored(Role::Admin, Perm::VolumeHigh), "собственный выбор сохранён");
        assert!(r.set_perm(Role::Admin, Perm::Volume, true));
        assert!(r.can(Role::Admin, Perm::VolumeHigh), "включили «до 50%»: «выше 50%» вернулась");
        assert!(r.set_perm(Role::Admin, Perm::VolumeHigh, false));
        assert!(r.set_perm(Role::Admin, Perm::Volume, false) && r.set_perm(Role::Admin, Perm::Volume, true));
        assert!(!r.can(Role::Admin, Perm::VolumeHigh), "если «выше 50%» была выключена, сама не включается");
        assert!(Perm::from_key("suggest").is_none() && Perm::from_key("themes").is_none(), "идеи и темы только у владельца");
    }

    #[test]
    fn old_format_keeps_choices_and_new_perms_get_defaults() {
        let (r, _a) = setup("legacy");
        // файл 0.6.0: пользователю разрешены только громкость и терминал
        std::fs::write(r.path_for_test(), r#"{"admins":{"ids":[],"usernames":[]},"perms":{"user":["volume","terminal"],"admin":["volume"]}}"#).unwrap();
        assert!(r.can(Role::User, Perm::Volume) && r.can(Role::User, Perm::Terminal));
        assert!(!r.can(Role::User, Perm::Rgb), "то, что владелец выключил, остаётся выключенным");
        assert!(!r.can(Role::Admin, Perm::Siren));
        assert!(r.can(Role::User, Perm::Soundboard), "новая функция получает значение по умолчанию");
        assert!(!r.can(Role::User, Perm::Listen));
        assert!(r.can(Role::Admin, Perm::Listen), "у админа новые функции включены по умолчанию");
        assert!(r.set_perm(Role::User, Perm::Listen, true) && r.can(Role::User, Perm::Listen));
        assert!(r.can(Role::User, Perm::Terminal), "после перезаписи старые выборы целы");
    }

    #[test]
    fn keys_roundtrip_and_fit_callback_limit() {
        for p in Perm::ALL {
            assert_eq!(Perm::from_key(p.key()), Some(p));
            assert!(format!("perm:admin:{}", p.key()).len() <= 64);
        }
        assert_eq!(Role::from_key("user"), Some(Role::User));
        assert_eq!(Role::from_key("owner"), None);
    }

    fn roles(tag: &str) -> Roles {
        let d = std::env::temp_dir().join(format!("zroles-mod-{tag}-{}", std::process::id()));
        let _ = fs::create_dir_all(&d);
        let _ = fs::remove_file(d.join("roles.json"));
        Roles::new(d.join("roles.json"), 1)
    }

    #[test]
    fn module_rights_inherit_then_override() {
        let r = roles("inh");
        assert!(r.can_mod(Role::Owner, "act_1", ModPerm::Cfg));
        assert!(r.can_mod(Role::Admin, "act_1", ModPerm::Run) && !r.can_mod(Role::Admin, "act_1", ModPerm::Cfg), "админу запуск можно, настройку нет, пока владелец не разрешит");
        assert!(!r.can_mod(Role::User, "act_1", ModPerm::Run), "у пользователя «Мои функции» выключены: модулей нет");
        r.set_perm(Role::User, Perm::Custom, true);
        assert!(r.can_mod(Role::User, "act_1", ModPerm::Run) && !r.can_mod(Role::User, "act_1", ModPerm::Cfg), "включили «Мои функции»: настройка всё равно закрыта");
        assert!(r.set_mod(Role::User, "act_1", ModPerm::Cfg, true) && r.set_mod(Role::User, "act_1", ModPerm::Run, false));
        assert!(!r.can_mod(Role::User, "act_1", ModPerm::Run) && r.can_mod(Role::User, "act_1", ModPerm::Cfg));
        assert!(r.can_mod(Role::User, "act_2", ModPerm::Run) && !r.can_mod(Role::User, "act_2", ModPerm::Cfg), "другой модуль не затронут");
        assert!(r.stored_mod(Role::User, "act_1", ModPerm::Cfg));
        r.set_perm(Role::User, Perm::Custom, false);
        assert!(!r.can_mod(Role::User, "act_2", ModPerm::Run) && !r.can_mod(Role::User, "act_1", ModPerm::Cfg), "выключили «Мои функции»: всё закрыто, выбор по модулям хранится");
        assert!(r.stored_mod(Role::User, "act_1", ModPerm::Cfg));
        assert!(!r.set_mod(Role::Owner, "act_1", ModPerm::Run, false));
    }

    #[test]
    fn module_rights_who_may_change_and_forget() {
        let r = roles("chg");
        assert!(r.may_change_mod(Role::Owner, Role::Admin, "a", ModPerm::Run) && r.may_change_mod(Role::Owner, Role::User, "a", ModPerm::Cfg));
        assert!(!r.may_change_mod(Role::Owner, Role::Owner, "a", ModPerm::Run) && !r.may_change_mod(Role::User, Role::User, "a", ModPerm::Run));
        assert!(r.may_change_mod(Role::Admin, Role::User, "a", ModPerm::Run) && !r.may_change_mod(Role::Admin, Role::Admin, "a", ModPerm::Run));
        assert!(!r.may_change_mod(Role::Admin, Role::User, "a", ModPerm::Cfg), "админ не выдаёт то, чего нет у него самого");
        r.set_mod(Role::Admin, "a", ModPerm::Cfg, true);
        assert!(r.may_change_mod(Role::Admin, Role::User, "a", ModPerm::Cfg));
        r.set_mod(Role::User, "a", ModPerm::Run, false);
        r.set_mod(Role::User, "b", ModPerm::Run, false);
        r.forget_mod("a");
        assert!(r.stored_mod(Role::User, "a", ModPerm::Run) && !r.stored_mod(Role::Admin, "a", ModPerm::Cfg), "после удаления права модуля сброшены");
        assert!(!r.stored_mod(Role::User, "b", ModPerm::Run), "чужой модуль не тронут, id с общим началом тоже");
        r.set_mod(Role::User, "act_1", ModPerm::Run, false);
        r.forget_mod("act_");
        assert!(!r.stored_mod(Role::User, "act_1", ModPerm::Run), "забывается только точный id");
    }

    #[test]
    fn old_roles_file_without_modules_still_loads() {
        let r = roles("old");
        fs::write(r.path_for_test(), r#"{"admins":{"ids":[7],"usernames":[]},"perms":{"admin":{},"user":{"custom":true}}}"#).unwrap();
        assert!(r.can_mod(Role::User, "x", ModPerm::Run) && !r.can_mod(Role::User, "x", ModPerm::Cfg) && r.admins().ids == vec![7]);
        r.set_mod(Role::User, "x", ModPerm::Run, false);
        let raw = fs::read_to_string(r.path_for_test()).unwrap();
        assert!(raw.contains("\"modules\"") && raw.contains("x:run") && raw.contains("\"custom\": true"), "{raw}");
    }
}
