//! Меню как данные: таблица кнопок и тексты. Порядок и подписи как у Python-версии (v2.7.1)
//! минус вырезанное для Мини 2 (камеры, охрана, звонки, прошивка).
use zstate::access::Users;
use zstate::roles::{Perm, Role};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    Cb(&'static str, &'static str),
    Url(&'static str, &'static str),
}
use Item::{Cb, Url};

pub type Rows = Vec<Vec<Item>>;

pub const CHANNEL: &str = "https://t.me/Yandex_Remote";

pub fn main_rows() -> Rows {
    vec![
        vec![Cb("🔔 Звуковые темы", "menu_sound_themes")],
        vec![Cb("🎚️ Громкость", "menu_volume"), Cb("🎵 Плеер и Музыка", "menu_media")],
        vec![Cb("🩺 Диагностика железа", "menu_hardware_health")],
        vec![Cb("🟣 Спросить у Алисы", "action_ask_alice"), Cb("💬 История диалогов", "menu_history")],
        vec![Cb("✨ Мои функции", "menu_custom_actions"), Cb("🎙️ Голосовое на колонку", "action_voice_walkie")],
        vec![Cb("🌈 Подсветка (RGB)", "menu_rgb"), Cb("⏰ Экран и Циферблат", "menu_screen")],
        vec![Cb("🔊 Саундборд и Мемы", "menu_audio"), Cb("⏱️ Таймер / Будильник", "menu_timer")],
        vec![Cb("🚫 Фейковый бан", "menu_fake_ban"), Cb("🚨 ГРОМКАЯ СИРЕНА", "menu_siren")],
        vec![Cb("👂 Прослушка (10 сек)", "action_listen"), Cb("🗣️ Сказать вслух (TTS)", "action_tts")],
        vec![Cb("🧹 Очистить кэш", "action_clean_cache"), Cb("⚡ Система / Fastfetch", "menu_sys")],
        vec![Cb("👥 Управление доступом", "menu_access"), Cb("💡 Идеи / Фиксы ⭐", "menu_suggestion")],
        vec![Url("📢 Телеграм Канал", CHANNEL), Cb("🔄 Обновить", "menu_main")],
    ]
}

/// Главный текст. Строки про звуковую тему и канал видит только владелец (у админов и пользователей их нет).
pub fn main_text(model: &str, target: &str, owner: bool) -> String {
    let extra = if owner { format!("🔔 **Тема звуков:** `Оригинал`\n📢 **Телеграм Канал:** {CHANNEL}\n") } else { String::new() };
    let target = crate::fmt::spoiler(target); // адрес колонки скрыт, открывается нажатием
    format!(
        "🤖 **Универсальный Центр Управления Станцией**\n\n\
         📻 **Устройство:** `{model}`\n\
         📡 **Статус:** `Онлайн` ({target})\n{extra}\n\
         Выбери нужный раздел кнопками ниже:"
    )
}

/// Разделы, перенесённые на Rust. Остальные кнопки отвечают всплывающим «ещё не перенесено».
pub fn is_ready(data: &str) -> bool {
    matches!(
        data,
        "menu_main"
            | "menu_terminal"
            | "menu_sys"
            | "menu_access"
            | "action_ping_test"
            | "sys_fastfetch"
            | "sys_storage"
            | "menu_volume"
            | "menu_hardware_health"
            | "action_clean_cache"
            | "cache_run"
            | "sys_reboot_ask"
            | "sys_reboot_confirm"
            | "access_new"
            | "access_del_user"
            | "menu_status"
            | "nav_back"
            | "menu_rgb"
            | "menu_screen"
            | "menu_timer"
            | "scr_custom"
            | "scr_clear"
            | "menu_workers"
            | "wrk_add"
            | "wrk_test"
            | "menu_custom_actions"
            | "menu_siren"
            | "menu_perms"
            | "perm_lock"
            | "menu_audio"
            | "noop"
            | "menu_history"
            | "action_listen"
            | "action_upload_script"
            | "menu_suggestion"
            | "hist_notify"
            | "hist_rec"
            | "up_run"
            | "up_add"
            | "menu_media"
            | "menu_sound_themes"
            | "menu_fake_ban"
            | "action_ask_alice"
            | "action_tts"
            | "action_voice_walkie"
    ) || data.starts_with("media_")
        || data.starts_with("set_theme:")
        || data.starts_with("theme_")
        || data.starts_with("fb_")
        || data.starts_with("term_exec_")
        || data.starts_with("term_rerun:")
        || data.starts_with("access_del:")
        || data.starts_with("access_deladm:")
        || data.starts_with("access_new:")
        || data.starts_with("vol_")
        || data.starts_with("rgb_")
        || data.starts_with("scr_")
        || data.starts_with("tmr_")
        || data.starts_with("alm_")
        || data.starts_with("snd_")
        || data.starts_with("hd_")
        || data.starts_with("wrk_")
        || data.starts_with("cust_")
        || data.starts_with("exec_c:")
        || data.starts_with("exec_ok:")
        || data.starts_with("siren_")
        || data.starts_with("perm_role:")
        || data.starts_with("perm:")
        || data.starts_with("perm_mods:")
        || data.starts_with("pmod:")
}

/// Какое право нужно для кнопки. `None` = доступна всем, кому открыт бот.
pub fn perm_for(data: &str) -> Option<Perm> {
    let exact = match data {
        "menu_volume" => Some(Perm::Volume),
        "menu_rgb" => Some(Perm::Rgb),
        "menu_screen" => Some(Perm::Screen),
        "menu_timer" => Some(Perm::Timer),
        "menu_hardware_health" => Some(Perm::Hardware),
        "action_ping_test" => Some(Perm::Net),
        "menu_terminal" => Some(Perm::Terminal),
        "action_upload_script" => Some(Perm::Custom),
        "menu_sys" | "sys_fastfetch" | "sys_storage" | "menu_status" | "action_clean_cache" | "cache_run" => Some(Perm::System),
        "sys_reboot_ask" | "sys_reboot_confirm" => Some(Perm::Reboot),
        "access_new" | "access_del_user" | "menu_perms" | "perm_lock" => Some(Perm::Access),
        "menu_custom_actions" => Some(Perm::Custom),
        "menu_siren" => Some(Perm::Siren),
        "menu_media" => Some(Perm::Media),
        "menu_audio" | "noop" => Some(Perm::Soundboard),
        "menu_history" => Some(Perm::History),
        "action_ask_alice" => Some(Perm::AskAlice),
        "action_voice_walkie" => Some(Perm::Walkie),
        "action_listen" => Some(Perm::Listen),
        "action_tts" => Some(Perm::Tts),
        "menu_fake_ban" => Some(Perm::FakeBan),
        _ => None,
    };
    if exact.is_some() {
        return exact;
    }
    [
        ("vol_", Perm::Volume),
        ("rgb_", Perm::Rgb),
        ("scr_", Perm::Screen),
        ("tmr_", Perm::Timer),
        ("alm_path", Perm::Custom),
        ("alm_up", Perm::Soundboard),
        ("alm_", Perm::Timer),
        ("snd_", Perm::Soundboard),
        ("hd_", Perm::History),
        ("hist_", Perm::History),
        ("up_", Perm::Custom),
        ("term_exec_", Perm::Terminal),
        ("term_rerun:", Perm::Terminal),
        ("access_del:", Perm::Access),
        ("access_new:", Perm::Access),
        ("cust_", Perm::Custom),
        ("exec_c:", Perm::Custom),
        ("exec_ok:", Perm::Custom),
        ("siren_", Perm::Siren),
        ("perm_role:", Perm::Access),
        ("perm:", Perm::Access),
        ("perm_mods:", Perm::Access),
        ("pmod:", Perm::Access),
        ("media_", Perm::Media),
        ("fb_", Perm::FakeBan),
    ]
    .into_iter()
    .find(|(pre, _)| data.starts_with(pre))
    .map(|(_, p)| p)
}

/// Кнопка относится к конкретному модулю: какой модуль и какое право нужно (запуск или настройка).
pub fn module_gate(data: &str) -> Option<(&str, zstate::roles::ModPerm)> {
    use zstate::roles::ModPerm::{Cfg, Run};
    for p in ["exec_c:", "exec_ok:"] {
        if let Some(id) = data.strip_prefix(p) {
            return Some((id, Run));
        }
    }
    if let Some(rest) = data.strip_prefix("cust_cf:") {
        return rest.rsplit_once(':').map(|(id, _)| (id, Cfg));
    }
    ["cust_open:", "cust_cfg:", "cust_rst:", "cust_vw:", "cust_cmd:", "cust_sil:", "cust_conf:", "cust_en:", "cust_del:"].into_iter().find_map(|p| data.strip_prefix(p).map(|id| (id, Cfg)))
}

/// Дополнительное право сверх основного: громкость выше 50% отдельным правом.
pub fn extra_perm(data: &str) -> Option<Perm> {
    let n: u8 = data.strip_prefix("vol_")?.parse().ok()?;
    (n > 50).then_some(Perm::VolumeHigh)
}

/// Добавлять и убирать звуки (в саундборде и звук будильника) могут только админы и владелец: это не право, которое можно выдать.
pub fn admins_only(data: &str) -> bool {
    matches!(data, "snd_add" | "alm_up") || data.starts_with("snd_rm") || data.starts_with("snd_ret")
}

/// Кнопки только для владельца: роли, права, назначение админов, Worker и часовой пояс.
pub fn owner_only(data: &str) -> bool {
    matches!(data, "access_new:admin" | "menu_workers" | "menu_suggestion" | "menu_sound_themes" | "vol_mode") || data.starts_with("wrk_") || data.starts_with("set_theme:") || data.starts_with("theme_") || data.starts_with("alm_tz:") || data.starts_with("access_deladm:")
}

pub const NOT_READY: &str = "🛠 Этот раздел ещё не перенесён на Rust-версию бота";

/// Список людей. `me`: если задан (смотрит обычный пользователь), чужие имена и ID скрыты за `*******`, видна только своя запись.
pub fn access_text(users: &Users, admins: &Users, owner: i64, me: Option<(i64, &str)>) -> String {
    let hide = |own: bool, shown: String| if me.is_none() || own { shown } else { "*******".to_string() };
    let list = |u: &Users, skip: i64| -> String {
        let mut v = Vec::new();
        for n in &u.usernames {
            v.push(format!("• {}", hide(me.is_some_and(|(_, mine)| !mine.is_empty() && mine == n.as_str()), format!("@{n}"))));
        }
        for id in &u.ids {
            if *id != skip {
                v.push(format!("• {}", hide(me.is_some_and(|(mid, _)| mid == *id), format!("ID: `{id}`"))));
            }
        }
        if v.is_empty() {
            "*(пока никого)*".to_string()
        } else {
            v.join("\n")
        }
    };
    // админы не дублируются в списке пользователей
    let plain = Users {
        ids: users.ids.iter().copied().filter(|i| !admins.ids.contains(i)).collect(),
        usernames: users.usernames.iter().filter(|n| !admins.usernames.contains(n)).cloned().collect(),
    };
    format!(
        "👥 **Управление доступом к Яндекс Станции**\n\n\
         👑 **Владелец:** {}\n\n\
         🛡️ **Админы:**\n{}\n\n\
         👤 **Пользователи:**\n{}\n\n\
         {}",
        hide(me.is_some_and(|(mid, _)| mid == owner), format!("`{owner}`")),
        list(admins, owner),
        list(&plain, owner),
        if me.is_some() { "Список доступен только для просмотра: имена других людей скрыты." } else { "Права ролей настраивает владелец, права пользователей может настраивать и админ (только в пределах своих).\nДобавить человека можно по **@username** или по цифровому ID." }
    )
}

pub fn access_rows(role: Role) -> Rows {
    let mut rows = Vec::new();
    if role != Role::User {
        rows.push(vec![Cb("➕ Добавить человека", "access_new"), Cb("🗑️ Удалить доступ", "access_del_user")]);
        rows.push(vec![Cb(if role == Role::Owner { "🛡️ Права ролей" } else { "🛡️ Права пользователей" }, "menu_perms"), Cb("🔄 Обновить", "menu_access")]);
    } else {
        rows.push(vec![Cb("🔄 Обновить", "menu_access")]);
    }
    rows.push(vec![Cb("⬅️ В главное меню", "menu_main")]);
    rows
}

pub const ADD_WHO_TEXT: &str = "➕ **Кого добавить?**\n\n👤 **Пользователь**: пользуется функциями, которые разрешил владелец.\n🛡️ **Админ**: шире права (по умолчанию всё, кроме настройки ролей). Назначать админов может только владелец.";

pub fn add_who_rows(owner: bool) -> Rows {
    let mut first = vec![Cb("👤 Пользователь", "access_new:user")];
    if owner {
        first.push(Cb("🛡️ Админ", "access_new:admin"));
    }
    vec![first]
}

pub fn add_person_prompt(role: Role) -> String {
    format!("{} **Введите @username или цифровой Telegram ID:**\n(Например: `@alex` или `123456789`. ID можно узнать в боте @userinfobot)\n\n*(Отправьте /cancel для отмены)*", if role == Role::Admin { "🛡️" } else { "👤" })
}

pub fn is_cancel(text: &str) -> bool {
    matches!(text.to_lowercase().as_str(), "/cancel" | "отмена" | "/menu")
}

/// Кнопки удаления: по строке на человека. Владелец в список не попадает; админов видит и снимает только владелец.
pub fn delete_list(users: &Users, admins: &Users, owner: i64, viewer_is_owner: bool) -> Vec<Vec<(String, String)>> {
    let mut rows = Vec::new();
    if viewer_is_owner {
        for u in &admins.usernames {
            rows.push(vec![(format!("🗑️ Снять админа @{u}"), format!("access_deladm:{u}"))]);
        }
        for id in &admins.ids {
            if *id != owner {
                rows.push(vec![(format!("🗑️ Снять админа ID {id}"), format!("access_deladm:{id}"))]);
            }
        }
    }
    for u in users.usernames.iter().filter(|n| !admins.usernames.contains(n)) {
        rows.push(vec![(format!("🗑️ Удалить @{u}"), format!("access_del:{u}"))]);
    }
    for id in users.ids.iter().filter(|i| **i != owner && !admins.ids.contains(i)) {
        rows.push(vec![(format!("🗑️ Удалить ID {id}"), format!("access_del:{id}"))]);
    }
    rows
}

pub const PERMS_TEXT: &str = "🛡️ **Права ролей**\n\nВыберите роль, затем включайте и выключайте функции. Владелец может всё всегда.\nИзменения действуют сразу, лишние кнопки у людей пропадают из меню.";

pub fn perms_rows() -> Rows {
    vec![vec![Cb("🛡️ Права админов", "perm_role:admin")], vec![Cb("👤 Права пользователей", "perm_role:user")]]
}

pub fn perms_mods_text(role: Role, custom_on: bool, empty: bool) -> String {
    let warn = if custom_on { "" } else { "\n\n⚠️ «Мои функции» у этой роли выключены: модулей у неё нет, пока их не включить в правах роли." };
    let none = if empty { "\n\nМодулей пока нет." } else { "" };
    format!("🧩 **Права по модулям: {}**\n\n▶️ запускать, ⚙️ настраивать (карточка модуля, конфиг, слова, команда, удаление).\n✅ можно, ⬜ нельзя. Выбор действует, пока у роли включены «Мои функции».{warn}{none}", role.label())
}

pub fn perms_role_text(role: Role) -> String {
    format!("{} **Права: {}**\n\n✅ включено, ⬜ выключено. Нажмите на функцию, чтобы переключить.", if role == Role::Admin { "🛡️" } else { "👤" }, role.label())
}

pub fn volume_text(vol: Option<u8>) -> String {
    let (bar, level) = match vol {
        Some(v) => (zstation::terminal::bar(v as u32), format!("{v}%")),
        None => (zstation::terminal::bar(0), "н/д".to_string()),
    };
    format!(
        "🎚️ **Управление громкостью Яндекс Станции**\n\n🔊 **Текущий уровень:** `[{bar}]` **{level}**\n\nВыберите желаемый уровень кнопками, выключите звук или просто отправьте число от 1 до 100:"
    )
}

pub fn volume_rows() -> Rows {
    vec![
        vec![Cb("10%", "vol_10"), Cb("25%", "vol_25"), Cb("40%", "vol_40"), Cb("55%", "vol_55")],
        vec![Cb("70%", "vol_70"), Cb("85%", "vol_85"), Cb("100% 🚀", "vol_100")],
        vec![Cb("🔇 Без звука (0%)", "vol_0"), Cb("🔉 Оптимально (65%)", "vol_65")],
        vec![Cb("🔄 Обновить", "menu_volume"), Cb("⬅️ В главное меню", "menu_main")],
    ]
}

/// Экран громкости: у владельца добавляется переключатель метода (штатный, как кнопки колонки, или тихий через amixer).
pub fn volume_rows_for(owner: bool, native: bool) -> Rows {
    let mut rows = volume_rows();
    if owner {
        let label = if native { "🔔 Метод: штатный (как кнопки)" } else { "🔕 Метод: тихий" };
        rows.insert(rows.len() - 1, vec![Cb(label, "vol_mode")]);
    }
    rows
}

pub fn hardware_rows() -> Rows {
    vec![vec![Cb("🔄 Обновить телеметрию", "menu_hardware_health")], vec![Cb("⬅️ В главное меню", "menu_main")]]
}

pub const REBOOT_ASK: &str = "⚠️ **Действительно перезагрузить Станцию?**";

pub fn reboot_rows() -> Rows {
    vec![vec![Cb("⚠️ ДА, ПЕРЕЗАГРУЗИТЬ", "sys_reboot_confirm")], vec![Cb("❌ Отмена", "menu_sys")]]
}

/// Меню подсветки для модели: на Мини 2 эффект «Спин» не работает, его там нет.
pub fn rgb_rows_for(model: &str) -> Rows {
    let mut rows = rgb_rows();
    if model.contains("Мини 2") {
        rows[1] = vec![Cb("🚨 Полиция", "rgb_police"), Cb("⚡ Вспышка", "rgb_notify")];
        rows[2] = vec![Cb("⏹️ Выключить RGB", "rgb_off")];
    }
    rows
}

pub fn rgb_text(model: &str) -> String {
    format!(
        "🌈 **Управление RGB подсветкой и светодиодами**\n\n📻 **Устройство:** `{model}`\n✨ *Поддержка моделей: Мини 1/2/3, Лайт 1/2*\n\nВыбери световую анимацию или цвет:"
    )
}

pub fn rgb_rows() -> Rows {
    vec![
        vec![Cb("🌈 Радуга", "rgb_rainbow"), Cb("💜 Дыхание", "rgb_breathe")],
        vec![Cb("🌀 Спин", "rgb_spin"), Cb("🚨 Полиция", "rgb_police")],
        vec![Cb("⚡ Вспышка", "rgb_notify"), Cb("⏹️ Выключить RGB", "rgb_off")],
        vec![Cb("🔴", "rgb_c_red"), Cb("🟢", "rgb_c_green"), Cb("🔵", "rgb_c_blue"), Cb("🟣", "rgb_c_purple")],
        vec![Cb("🟡", "rgb_c_orange"), Cb("🩵", "rgb_c_cyan"), Cb("🌸", "rgb_c_pink"), Cb("⚪", "rgb_c_white")],
        vec![Cb("⬅️ В главное меню", "menu_main")],
    ]
}

pub fn screen_text(model: &str, has_screen: bool) -> String {
    if has_screen {
        "⏰ **Управление экраном и циферблатом**\nЯркость и свой текст:".to_string()
    } else {
        format!(
            "⏰ **Экран и Циферблат**\n\nℹ️ Подключенное устройство: **{model}**.\nУ этой колонки не найден светодиодный экран/часы (в системе нет их светодиодов), поэтому функции экрана недоступны."
        )
    }
}

pub fn screen_rows(has_screen: bool) -> Rows {
    if !has_screen {
        return vec![vec![Cb("⬅️ В главное меню", "menu_main")]];
    }
    vec![
        vec![Cb("🔆 100% Яркость (Обход ALS)", "scr_bright_max"), Cb("🌙 Ночь 10%", "scr_bright_night")],
        vec![Cb("✍️ Ввести свой текст", "scr_custom"), Cb("⏹️ Очистить", "scr_clear")],
        vec![Cb("⬅️ В главное меню", "menu_main")],
    ]
}

pub const SCREEN_PROMPT: &str = "✍️ **Отправь мне текст или цифры (до 4 символов) для экрана:**\n\n*(Отправьте /cancel для отмены или нажмите «Назад»)*";

pub struct TimerView {
    pub timer_left: Option<u64>,
    /// (время срабатывания «ЧЧ:ММ», секунд до него)
    pub alarm: Option<(String, u64)>,
    pub ringing: bool,
    pub tz_min: i32,
    pub tz_set: bool,
    pub sound: String,
    pub has_display: bool,
    /// Часовой пояс видит и меняет только владелец.
    pub owner: bool,
}

pub fn timer_text(v: &TimerView) -> String {
    let mut st = String::new();
    if let Some(s) = v.timer_left {
        st.push_str(&format!("\n\n⏳ **Таймер идёт**, осталось примерно `{}` мин `{:02}` с", s / 60, s % 60));
    }
    if let Some((clock, left)) = &v.alarm {
        st.push_str(&format!("\n\n⏰ **Будильник на {clock}** ({})", zstation::clock::fmt_in(*left)));
    }
    if v.ringing {
        st.push_str("\n\n🔔 **Сейчас звонит.** Нажмите «Выключить звук».");
    }
    let tz = if !v.owner {
        String::new()
    } else if v.tz_set {
        format!("\n🌍 Часовой пояс: **{}** (часы колонки идут по GMT, будильнику нужен ваш пояс)", zstation::clock::fmt_tz(v.tz_min))
    } else {
        format!("\n🌍 Часовой пояс: **{}** (не задан, подстройте кнопками: часы колонки идут по GMT)", zstation::clock::fmt_tz(v.tz_min))
    };
    let display = if v.has_display { "Время тикает прямо на лицевом дисплее Станции!\n" } else { "" };
    format!(
        "⏱️ **Таймер / Будильник**\n\n⏳ **Таймер** — выбери готовое время или отправь:\n`/alarm 10m` \\\\ `/alarm 30s`.\n{display}⏰ **Будильник** — сработает в заданное время суток: кнопка ниже или `/alarm 07:30`.\n\n🔔 Звук: **{}**{tz}{st}",
        v.sound
    )
}

pub fn timer_rows(v: &TimerView) -> Vec<Vec<(String, String)>> {
    let b = |t: &str, d: &str| (t.to_string(), d.to_string());
    let mut rows = vec![
        vec![b("⏱️ 1 мин", "tmr_60"), b("⏱️ 3 мин", "tmr_180"), b("⏱️ 5 мин", "tmr_300")],
        vec![b("⏱️ 10 мин", "tmr_600"), b("⏱️ 15 мин", "tmr_900"), b("⏱️ 30 мин", "tmr_1800")],
        vec![b("⏰ Будильник на время", "alm_set"), b("🔔 Звук", "alm_sound")],
        vec![b("⏹️ ОСТАНОВИТЬ ТАЙМЕР", "tmr_stop"), b("🚫 Отменить будильник", "alm_cancel")],
    ];
    if v.ringing {
        rows.insert(0, vec![b("🔕 Выключить звук", "alm_stop")]);
    }
    if v.owner {
        rows.push(vec![b("🌍 −1 ч", "alm_tz:-60"), b("−30 мин", "alm_tz:-30"), b("+30 мин", "alm_tz:30"), b("🌍 +1 ч", "alm_tz:60")]);
    }
    rows.push(vec![b("⬅️ В главное меню", "menu_main")]);
    rows
}

pub fn alarm_prompt(tz_min: i32) -> String {
    format!("⏰ **Во сколько сработает будильник?**\n\nОтправьте время суток: `7:30`, `07:30` или `0730`.\nУчитывается пояс {}.\n\n*(Отправьте /cancel для отмены)*", zstation::clock::fmt_tz(tz_min))
}

pub const SOUND_PAGE: usize = 10;

pub fn sounds_text(current: &str) -> String {
    format!("🔔 **Звук таймера и будильника**\n\nСейчас: **{current}**\nПо умолчанию «Звонок». Другой звук можно взять из папки `sounds` на колонке (туда установщик выгружает звуки), указать свой путь к wav-файлу или загрузить свой файл: бот проверит, нет ли такого же среди имеющихся, и возьмёт его.\nСирены здесь нет: она перенесена в саундборд.")
}

pub fn sounds_rows(is_default: bool) -> Vec<Vec<(String, String)>> {
    let b = |t: &str, d: &str| (t.to_string(), d.to_string());
    vec![
        vec![b(if is_default { "✅ Звонок (по умолчанию)" } else { "📞 Звонок (по умолчанию)" }, "alm_def")],
        vec![b("📁 Из папки sounds", "alm_pick:0")],
        vec![b("📌 Свой путь", "alm_path"), b("⬆️ Загрузить свой", "alm_up")],
    ]
}

/// Кнопки списка звуков по 2 в ряд и стрелки страниц. `item` и `page_cb` получают номер звука или страницы.
pub fn paged_rows(names: &[String], page: usize, selected: Option<&str>, item: impl Fn(usize) -> String, page_cb: impl Fn(usize) -> String) -> Vec<Vec<(String, String)>> {
    let pages = names.len().div_ceil(SOUND_PAGE).max(1);
    let page = page.min(pages - 1);
    let mut rows: Vec<Vec<(String, String)>> = Vec::new();
    for chunk in names.iter().enumerate().skip(page * SOUND_PAGE).take(SOUND_PAGE).collect::<Vec<_>>().chunks(2) {
        rows.push(chunk.iter().map(|(i, n)| {
            let short: String = n.chars().take(16).collect();
            (format!("{}🎵 {short}", if selected == Some(n.as_str()) { "✅ " } else { "" }), item(*i))
        }).collect());
    }
    if pages > 1 {
        let mut nav = Vec::new();
        if page > 0 {
            nav.push(("◀️".to_string(), page_cb(page - 1)));
        }
        nav.push((format!("{}/{}", page + 1, pages), "noop".to_string()));
        if page + 1 < pages {
            nav.push(("▶️".to_string(), page_cb(page + 1)));
        }
        rows.push(nav);
    }
    rows
}

pub fn pick_text(count: usize) -> String {
    format!("📁 **Звуки в папке sounds:** {count}\nНажмите на звук: он сыграется один раз и станет звуком таймера и будильника.")
}

pub const SOUND_PATH_PROMPT: &str = "📌 **Отправьте полный путь к wav-файлу на колонке**\n(Например: `/bkupgrade/data/opt/sounds/my.wav`)\n\n*(Отправьте /cancel для отмены)*";

pub const SOUND_UPLOAD_PROMPT: &str = "⬆️ **Отправьте звук файлом или голосовым** (.wav, .mp3, .ogg…).\nЕсли такой же звук уже есть в папке, бот возьмёт имеющийся.\n\n*(Отправьте /cancel для отмены)*";

pub fn board_text(count: usize) -> String {
    format!("🔊 **Саундборд и мемные звуки**\n\nНажмите на звук, он сразу сыграется на колонке. Остановить: кнопка «Стоп» или голосом «Алиса, стоп».\n🎵 Звуков в саундборде: **{count}**\nЗвуки играют на текущей громкости. Свой звук: «➕ Добавить», ненужный: «➖ Убрать».")
}

/// `returnable`: есть звуки, лежащие на колонке, но не входящие в саундборд.
pub fn board_rows(names: &[String], page: usize, returnable: bool) -> Vec<Vec<(String, String)>> {
    let mut rows = paged_rows(names, page, None, |i| format!("snd_play:{i}"), |p| format!("snd_page:{p}"));
    rows.push(vec![("⏹️ Стоп".to_string(), "snd_stop".to_string()), ("➕ Добавить звук".to_string(), "snd_add".to_string())]);
    let mut second = vec![("➖ Убрать звук".to_string(), "snd_rmlist".to_string())];
    if returnable {
        second.push(("↩️ Вернуть убранные".to_string(), "snd_retlist".to_string()));
    }
    rows.push(second);
    rows
}

pub fn board_remove_text(count: usize) -> String {
    format!("➖ **Какой звук убрать из саундборда?** (всего {count})\n\nЗвук, который нужен другим функциям (сирена, фейковый бан, звонок таймера), только пропадёт из саундборда, а файл останется на колонке. Звук, нужный лишь саундборду, будет удалён и как файл.")
}

pub fn board_remove_rows(names: &[String], page: usize) -> Vec<Vec<(String, String)>> {
    paged_rows(names, page, None, |i| format!("snd_rm:{i}"), |p| format!("snd_rmpage:{p}"))
}

pub fn board_remove_ask(name: &str) -> String {
    format!("⚠️ **Убрать звук «{name}»?**\n\nЗвук будет убран не только из меню: **вместе с ним с колонки удалится сам звуковой файл**, вернуть его будет нельзя (только загрузить заново).\nЭто предупреждение показывается один раз, дальше звуки убираются сразу.")
}

pub fn board_remove_ask_rows(i: usize) -> Vec<Vec<(String, String)>> {
    vec![vec![("🗑️ Да, убрать и удалить файл".to_string(), format!("snd_rmok:{i}"))], vec![("❌ Отмена".to_string(), "snd_rmlist".to_string())]]
}

pub fn board_return_text(count: usize) -> String {
    format!("↩️ **Звуки на колонке, которых нет в саундборде:** {count}\nНажмите на звук, чтобы вернуть его в саундборд.")
}

pub fn board_return_rows(names: &[String], page: usize) -> Vec<Vec<(String, String)>> {
    paged_rows(names, page, None, |i| format!("snd_ret:{i}"), |p| format!("snd_retpage:{p}"))
}

pub fn workers_text(list: &[String], note: Option<&str>) -> String {
    let body = if list.is_empty() {
        "*(не задано ни одного)*".to_string()
    } else {
        list.iter().enumerate().map(|(i, u)| format!("{}. `{u}`", i + 1)).collect::<Vec<_>>().join("\n")
    };
    let n = note.map(|n| format!("{n}\n\n")).unwrap_or_default();
    format!(
        "{n}☁️ **Управление Cloudflare Worker**\n\n{body}\n\nWorker — запасной путь в Telegram: пробуются по порядку после остальных путей (порядок задаёт `route_order`).\nАдрес вида `https://имя.аккаунт.workers.dev` (Legacy WebSocket, путь `/apiws`)."
    )
}

pub fn workers_rows(list: &[String]) -> Vec<Vec<(String, String)>> {
    let mut rows = Vec::new();
    for (i, u) in list.iter().enumerate().take(8) {
        let host: String = u.trim_start_matches("https://").trim_start_matches("http://").chars().take(22).collect();
        rows.push(vec![(format!("✏️ {} · {host}", i + 1), format!("wrk_edit:{i}")), (format!("🗑️ {}", i + 1), format!("wrk_del:{i}"))]);
    }
    let mut ctl = vec![("➕ Добавить".to_string(), "wrk_add".to_string())];
    if !list.is_empty() {
        ctl.push(("🧪 Проверить все".to_string(), "wrk_test".to_string()));
    }
    rows.push(ctl);
    rows
}

pub const WORKER_ADD_PROMPT: &str = "☁️ **Отправьте адрес Worker:**\n(Например: `https://tg.мойаккаунт.workers.dev`)\n\nПосле добавления сразу проверю, отвечает ли он.\n\n*(Отправьте /cancel для отмены)*";

pub fn worker_edit_prompt(n: usize, cur: &str) -> String {
    format!("✏️ **Новый адрес для Worker №{n}**\nСейчас: `{cur}`\n\nОтправьте новый адрес.\n\n*(Отправьте /cancel для отмены)*")
}

pub fn custom_list_text(model: &str, voice_enabled: bool) -> String {
    format!(
        "✨ **Мои функции: модули**\n\n📻 **Устройство:** `{model}`\nМодули работают поверх бота: скрипт «Reboot» (выключен по умолчанию) и то, что добавите вы. Кнопка с названием запускает модуль, ⚙️ открывает настройки: включение, команда, слова для голоса, удаление. ⚪ значит, что модуль выключен.\n\n🎙️ **Голосовые триггеры:** {}\nМодулю можно назначить слово: после «Алиса, …» колонка записывает распознанную фразу в свой журнал, и если она целиком совпала со словом, включённый модуль запускается сам. По умолчанию выключено.",
        if voice_enabled { "**ВКЛЮЧЕНЫ**" } else { "выключены" }
    )
}

#[cfg(test)]
pub fn custom_list_rows(actions: &[zstate::actions::Action], voice_enabled: bool) -> Vec<Vec<(String, String)>> {
    custom_list_rows_for(actions, voice_enabled, |_| (true, true))
}

/// `access` говорит, можно ли человеку запускать модуль и настраивать его; модуль без обоих прав в списке не показывается.
pub fn custom_list_rows_for(actions: &[zstate::actions::Action], voice_enabled: bool, access: impl Fn(&zstate::actions::Action) -> (bool, bool)) -> Vec<Vec<(String, String)>> {
    let b = |t: &str, d: &str| (t.to_string(), d.to_string());
    let mut rows: Vec<Vec<(String, String)>> = actions
        .iter()
        .filter_map(|a| {
            let (run, cfg) = access(a);
            let title = if a.enabled { a.title.clone() } else { format!("⚪ {}", a.title) };
            match (run, cfg) {
                (true, true) => Some(vec![(title, format!("exec_c:{}", a.id)), b("⚙️", &format!("cust_open:{}", a.id))]),
                (true, false) => Some(vec![(title, format!("exec_c:{}", a.id))]),
                (false, true) => Some(vec![(format!("🔒 {title}"), format!("cust_open:{}", a.id))]),
                (false, false) => None,
            }
        })
        .take(30)
        .collect();
    rows.push(vec![b("➕ Добавить функцию", "cust_add"), b("📤 Загрузить скрипт", "action_upload_script")]);
    rows.push(vec![b(if voice_enabled { "🔴 Выключить голосовые триггеры" } else { "🟢 Включить голосовые триггеры" }, "cust_voice")]);
    rows
}

/// Текст из файла модуля безопасен для разметки: служебные знаки экранируются.
pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '\\' | '`' | '*' | '_' | '[' | ']' | '~' | '<' | '>') {
            o.push('\\');
        }
        o.push(c);
    }
    o
}

/// Значение внутри обратных кавычек: сама кавычка заменяется, чтобы не порвать разметку.
fn code(s: &str) -> String {
    format!("`{}`", s.replace('`', "'"))
}

pub fn custom_open_text(a: &zstate::actions::Action) -> String {
    let words = if a.voice.is_empty() { "*(не заданы)*".to_string() } else { a.voice.iter().map(|w| format!("`{w}`")).collect::<Vec<_>>().join(", ") };
    let ver = if a.version.is_empty() { String::new() } else { format!(" {}", code(&format!("v{}", a.version))) };
    let author = if a.author.is_empty() { String::new() } else { format!("\n👤 {}", esc(&a.author)) };
    let desc = if a.desc.is_empty() { String::new() } else { format!("{}\n\n", esc(&a.desc)) };
    let cfg = if a.cfg.is_empty() { String::new() } else { format!("\n🧩 **Конфиг:** {}", a.cfg.iter().map(|f| format!("`{}`", f.key)).collect::<Vec<_>>().join(", ")) };
    format!(
        "⚙️ **{}**{ver}{author}\n\n{desc}{}\n\n💻 **Команда:**\n```text\n{}\n```\n🎙️ **Слова-триггеры:** {words}\n🔇 **Глушить колонку при голосовом запуске:** {}\n❓ **Спрашивать перед запуском кнопкой:** {}{cfg}",
        esc(&a.title),
        if a.enabled { "🟢 **Модуль включён**" } else { "⚪ **Модуль выключен:** не запускается ни кнопкой, ни голосом" },
        a.cmd.replace("```", "`\u{200b}``"),
        if a.silence { "да (ответ Алисы не прозвучит)" } else { "нет" },
        if a.confirm { "да" } else { "нет" }
    )
}

pub fn custom_open_rows(a: &zstate::actions::Action) -> Vec<Vec<(String, String)>> {
    let b = |t: &str, d: String| (t.to_string(), d);
    let mut rows = vec![vec![b(if a.enabled { "🔴 Выключить модуль" } else { "🟢 Включить модуль" }, format!("cust_en:{}", a.id))]];
    if !a.cfg.is_empty() {
        rows.push(vec![b("🧩 Конфиг модуля", format!("cust_cfg:{}", a.id))]);
    }
    rows.extend([
        vec![b("▶️ Запустить", format!("exec_c:{}", a.id)), b("🗑️ Удалить", format!("cust_del:{}", a.id))],
        vec![b("🎙️ Слова-триггеры", format!("cust_vw:{}", a.id)), b("✏️ Команда", format!("cust_cmd:{}", a.id))],
        vec![b(if a.silence { "🔇 Глушение: вкл" } else { "🔈 Глушение: выкл" }, format!("cust_sil:{}", a.id)), b(if a.confirm { "❓ Вопрос: вкл" } else { "❓ Вопрос: выкл" }, format!("cust_conf:{}", a.id))],
    ]);
    rows
}

pub fn custom_cfg_text(a: &zstate::actions::Action) -> String {
    let ver = if a.version.is_empty() { String::new() } else { format!(" {}", code(&format!("v{}", a.version))) };
    let fields: Vec<String> = a
        .cfg
        .iter()
        .map(|f| {
            let doc = if f.doc.is_empty() { String::new() } else { format!(" · {}", esc(&f.doc)) };
            let own = if f.value.is_some() { "" } else { " *(по умолчанию)*" };
            format!("▫️ `{}`{doc}\nСейчас: {}{own}", f.key, code(&f.shown()))
        })
        .collect();
    format!("🧩 **Конфиг: {}**{ver}\n\nНажмите на параметр, чтобы изменить. Скрипт получает значения переменными `CFG_<ИМЯ>`; `bool` приходит как 1 или 0.\n\n{}", esc(&a.title), fields.join("\n\n"))
}

pub fn custom_cfg_rows(a: &zstate::actions::Action) -> Vec<Vec<(String, String)>> {
    let mut rows: Vec<Vec<(String, String)>> = a
        .cfg
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let icon = match f.kind {
                zstate::modmeta::CfgKind::Bool => if f.effective() == "1" { "✅" } else { "⬜" },
                zstate::modmeta::CfgKind::Secret => "🔒",
                _ => "✏️",
            };
            let v: String = f.shown().chars().take(18).collect();
            (format!("{icon} {}: {v}", f.key), format!("cust_cf:{}:{i}", a.id))
        })
        .map(|r| vec![r])
        .collect();
    rows.push(vec![("♻️ Сбросить всё".to_string(), format!("cust_rst:{}", a.id)), ("⚙️ К модулю".to_string(), format!("cust_open:{}", a.id))]);
    rows
}

pub fn cust_cfg_prompt(title: &str, f: &zstate::modmeta::CfgField) -> String {
    let kind = match f.kind {
        zstate::modmeta::CfgKind::Bool => "«да» или «нет»",
        zstate::modmeta::CfgKind::Int => "целое число",
        zstate::modmeta::CfgKind::Text => "текст",
        zstate::modmeta::CfgKind::Secret => "текст (в меню он будет скрыт, ваше сообщение бот сразу удалит)",
    };
    let doc = if f.doc.is_empty() { String::new() } else { format!("{}\n", esc(&f.doc)) };
    let default = if f.kind == zstate::modmeta::CfgKind::Secret && !f.default.is_empty() { "скрыто".to_string() } else if f.default.is_empty() { "пусто".to_string() } else { f.default.clone() };
    format!("🧩 `{}` · {}\n{doc}\nОтправьте новое значение: {kind}. Чтобы вернуть значение по умолчанию ({}), отправьте `-`.\n\n*(Отправьте /cancel для отмены)*", f.key, esc(title), code(&default))
}

pub fn custom_confirm_text(a: &zstate::actions::Action) -> String {
    format!("❓ **Запустить «{}»?**\n```text\n{}\n```", a.title, a.cmd.replace("```", "`\u{200b}``"))
}

pub fn custom_confirm_rows(a: &zstate::actions::Action) -> Vec<Vec<(String, String)>> {
    vec![vec![("✅ Да, запустить".to_string(), format!("exec_ok:{}", a.id))], vec![("❌ Отмена".to_string(), "menu_custom_actions".to_string())]]
}

pub const CUST_TITLE_PROMPT: &str = "➕ **Название новой функции** (оно станет кнопкой, можно с эмодзи, до 40 символов):\n\n*(Отправьте /cancel для отмены)*";

pub fn cust_cmd_prompt(title: &str) -> String {
    format!("💻 **Команда для «{title}»:**\nЛюбая команда или путь к скрипту на Станции, например `sh /bkupgrade/data/opt/custom_scripts/my.sh` или `amixer sset Master 200`.\n\n*(Отправьте /cancel для отмены)*")
}

pub fn cust_words_prompt(title: &str) -> String {
    format!("🎙️ **Слова-триггеры для «{title}»** через запятую (например `ребут, reboot`).\nСлово должно быть всей фразой после «Алиса», не частью предложения. Чтобы убрать триггеры, отправьте `-`.\n\n*(Отправьте /cancel для отмены)*")
}

pub fn history_text(recording: bool) -> String {
    format!(
        "💬 **История запросов и диалогов с Алисой**\n\nЗдесь сохраняются **настоящие слова** из разговоров со Станцией:\n• 🗣️ Точный текст того, о чём вы спросили Алису\n• 🟣 Подлинный ответ Алисы словами\n\nЗапись истории: **{}**. Хранятся последние 31 день.\nВыберите дату для просмотра архива диалогов:",
        if recording { "включена" } else { "выключена" }
    )
}

pub fn history_rows(dates: &[(String, usize)], today: &str, notify: bool, recording: bool) -> Vec<Vec<(String, String)>> {
    let mut rows: Vec<Vec<(String, String)>> = Vec::new();
    for pair in dates.iter().take(16).collect::<Vec<_>>().chunks(2) {
        rows.push(pair.iter().map(|(d, n)| (if d == today { format!("📅 {d} (Сегодня: {n})") } else { format!("📅 {d} ({n})") }, format!("hd_{d}"))).collect());
    }
    rows.push(vec![(if notify { "🔔 Уведомления в чат: ВКЛ" } else { "🔕 Уведомления в чат: ВЫКЛ" }.to_string(), "hist_notify".to_string())]);
    rows.push(vec![(if recording { "⏺️ Запись: ВКЛ" } else { "⏹️ Запись: ВЫКЛ" }.to_string(), "hist_rec".to_string()), ("🔄 Обновить".to_string(), "menu_history".to_string())]);
    rows
}

pub fn history_day_text(date: &str, entries: &[zstate::history::Entry]) -> String {
    if entries.is_empty() {
        return format!("📅 **История диалогов за {date}**\n\nВ этот день обращений к колонке не зафиксировано.");
    }
    let total = entries.len();
    let mut text = format!("📅 **История диалогов за {date}**\nВсего разговоров за день: **{total}**\n━━━━━━━━━━━━━━━━━━━━━\n\n");
    for e in entries {
        let icon = match e.kind.as_str() {
            "music" => "🎵",
            "intercom" => "🎙️",
            _ => "🟣",
        };
        let line = format!("`[{}]` 🗣️ **Вы:** «{}»\n└ {icon} **Алиса:** «{}»\n\n", e.time, e.user, e.alice);
        if text.chars().count() + line.chars().count() > 3800 {
            text.push_str(&format!("... *(показаны записи из {total})*\n"));
            break;
        }
        text.push_str(&line);
    }
    text
}

pub fn history_day_rows() -> Rows {
    vec![vec![Cb("📅 К выбору даты", "menu_history")]]
}

pub fn media_text(vol: Option<u8>) -> String {
    let v = vol.map(|v| format!("{v}%")).unwrap_or_else(|| "н/д".into());
    format!("🎵 **Управление медиаплеером и музыкой**\n\n🔊 **Текущая громкость:** `{v}`\n\nБыстрое управление Яндекс Музыкой и треками на Станции:")
}

pub fn media_rows() -> Rows {
    vec![
        vec![Cb("▶️ Включи музыку", "media_play"), Cb("⏸️ Пауза", "media_pause")],
        vec![Cb("⏮️ Назад", "media_prev"), Cb("⏭️ Дальше", "media_next")],
        vec![Cb("⏹️ Стоп", "media_stop"), Cb("🔁 Моя волна", "media_wave")],
        vec![Cb("🎚️ Настроить громкость", "menu_volume")],
        vec![Cb("⬅️ В главное меню", "menu_main")],
    ]
}

pub fn themes_text(theme: &str, ask: bool, reply: bool) -> String {
    let st = |on: bool, icon: &str| if on { format!("ВКЛ {icon}") } else { "ВЫКЛ ⚪".to_string() };
    format!(
        "🔔 **Кастомные звуковые темы (Озвучка событий)**\n\n🎨 **Активная тема:** `{}`\n👂 **Звук при обращении к Алисе:** `{}`\n🟣 **Звук при ответе Алисы:** `{}`\n\nПри обращении к Станции или получении ответа колонка моментально проигрывает фирменный звуковой сигнал выбранной темы.",
        zstation::alice::theme_name(theme),
        st(ask, "🔔"),
        st(reply, "💬")
    )
}

pub fn themes_rows(theme: &str, ask: bool, reply: bool) -> Vec<Vec<(String, String)>> {
    let t = |key: &str, name: &str| (format!("{}{name}", if key == theme || (theme.is_empty() && key == "yandex") { "👉 " } else { "" }), format!("set_theme:{key}"));
    let b = |t: &str, d: &str| (t.to_string(), d.to_string());
    vec![
        vec![t("yandex", "🟣 Яндекс Станция"), t("windows", "💻 Windows XP/11")],
        vec![t("cyberpunk", "🤖 Cyberpunk / Discord"), t("portal", "☢️ Half-Life / Portal")],
        vec![t("retro", "🍄 Ретро 8-bit Mario")],
        vec![b(&format!("👂 Звук при вопросе: {}", if ask { "ВКЛ 🔔" } else { "ВЫКЛ ⚪" }), "theme_ask"), b(&format!("💬 Звук при ответе: {}", if reply { "ВКЛ 💬" } else { "ВЫКЛ ⚪" }), "theme_reply")],
        vec![b("▶️ Прослушать активную тему", "theme_test")],
        vec![b("⬅️ В главное меню", "menu_main")],
    ]
}

pub const FAKE_BAN_PHRASE: &str = "Станция заблокирована в связи с нарушением целостности программного обеспечения. Обратитесь в службу поддержки Яндекса.";

pub fn fake_ban_text(auto: bool) -> String {
    let st = if auto { "🟢 ВКЛЮЧЕН (Пранк активен!) 🔴" } else { "⚪ Выключен" };
    format!(
        "🚫 **Фейковый бан Яндекс Станции (Пранк)**\n\n🪤 **Авто-бан при вопросах:** {st}\n\nПри срабатывании верхнее кольцо загорается **ярко-красным цветом**, и Алиса официальным системным голосом произносит:\n💬 *«{FAKE_BAN_PHRASE}»*\n\n• **▶️ Запустить бан сейчас**: немедленный запуск на колонке.\n• **🪤 Авто-бан при вопросах**: колонка мгновенно зажжётся красным и выдаст сообщение о блокировке, как только кто-то обратится к Алисе вслух или задаст вопрос боту!\n• **⚪ Сбросить подсветку**: выключить красный диод."
    )
}

pub fn fake_ban_rows(auto: bool) -> Rows {
    vec![
        vec![Cb("▶️ Запустить бан сейчас", "fb_now")],
        vec![Cb(if auto { "🪤 Авто-бан при вопросах: ВКЛ 🔴" } else { "🪤 Авто-бан при вопросах: ВЫКЛ ⚪" }, "fb_auto")],
        vec![Cb("⚪ Сбросить подсветку (Выкл красный)", "fb_reset")],
        vec![Cb("⬅️ В главное меню", "menu_main")],
    ]
}

pub const WALKIE_TEXT: &str = "🎙️ **Режим рации (Голосовое сообщение на колонку)**\n\nЗажмите кнопку микрофона 🎤 в Telegram, наговорите сообщение и отправьте прямо в этот чат!\n\n▶️ **Как работает рация:**\n1. Станция мгновенно включит бирюзовую подсветку и воспроизведёт ваш голос прямо в комнате на текущей громкости колонки.\n2. Сразу после окончания сообщения колонка запишет **10 секунд ответа** из комнаты через микрофоны и пришлёт вам аудиозапись в ответ!\n\n💡 *Голосовые можно слать в любой момент прямо в чат, без захода в это меню.*";

pub const ASK_PROMPT: &str = "🟣 **Спросить у Алисы**\n\nНапишите любой вопрос или команду текстом в чат (например:\n• *«Какая погода в Москве?»*\n• *«Расскажи анекдот»*\n• *«Сколько будет 25 умножить на 4?»*\n• *«Сделай потише»*)\n\nНастоящая Алиса ответит голосом через динамик вашей Станции, а её ответ появится здесь в чате.\n\n👇 **Отправьте ваш вопрос следующим сообщением:**\n*(Отправьте /cancel для отмены)*";

pub const TTS_PROMPT: &str = "🗣️ **Сказать вслух**\n\nОтправьте текст (до 300 знаков), который колонка должна произнести голосом Алисы:\n*(Отправьте /cancel для отмены)*";

pub const SUGGEST_TEXT: &str = "💡 **Предложить улучшение или новую функцию**\n\nМожно предложить любую функцию для бота, сообщить об ошибке или прислать готовое обновление (ZIP-архивом).\n\n⭐ **Награда 15 звёзд Telegram Stars**: если идея окажется полезной, качественной и понравится сообществу.\n\n📋 **Шаблон оформления:**\n```text\n-Что улучшено/добавлено: (идея, предложение или фикс)\n-Автор: (ник в Telegram или имя)\n```\n*(Готовый фикс или код приложите ZIP-архивом к сообщению.)*\n\n🚀 **Заявки принимает бот поддержки** @YandexRemoteSupport_bot.\n📢 **Официальный канал:** https://t.me/Yandex_Remote";

pub fn suggest_rows() -> Rows {
    vec![vec![Url("📢 Телеграм Канал", CHANNEL)], vec![Url("🚀 Открыть @YandexRemoteSupport_bot", "https://t.me/YandexRemoteSupport_bot")]]
}

pub fn script_upload_prompt(bot: &str) -> String {
    let link = if bot.is_empty() || bot == "?" { "кнопка ниже пришлёт его в чат".to_string() } else { format!("[тут](https://t.me/{bot}?start=module_example)") };
    format!("📤 **Загрузка скрипта на Яндекс Станцию**\n\nПришлите файлом ваш скрипт или программу (`.sh`, `.py`, бинарник, конфиг, до 2 МБ).\n\n⚙️ **Что сделает бот:**\n1. Сохранит файл на колонке: `/bkupgrade/data/opt/custom_scripts/<имя>`\n2. Выставит права на выполнение (`chmod 755`)\n3. Прочитает шапку файла: название, версию, автора, слова для голоса и параметры конфига\n4. Предложит запустить сразу или добавить модулем в «✨ Мои функции»\n\n🧩 **Как сделать хороший модуль:** пример готового шаблона с шапкой, словами и конфигом можно увидеть {link}.\n\n*(Отправьте /cancel для отмены)*")
}

pub fn script_upload_rows() -> Vec<Vec<(String, String)>> {
    vec![vec![("📄 Прислать пример модуля".to_string(), "cust_example".to_string())]]
}

pub const EXAMPLE_CAPTION: &str = "📄 **Шаблон модуля**\n\nПоправьте шапку и код и пришлите файл обратно через «Загрузить скрипт»: бот покажет название, версию, слова и настройки.";

pub const EXAMPLE_HELP: &str = "📘 **Как устроен модуль**\n\nВ начале файла шапка: строки `# meta поле: значение` (читаются первые 80 строк).\n`name` название до 40 символов, `version`, `developer`, `description`, `words` слова для голоса через запятую, `silence` (yes/no: глушить колонку при голосовом запуске), `confirm` (yes/no: спрашивать перед запуском кнопкой).\n\nКонфиг: строки `# cfg КЛЮЧ | тип | по умолчанию | описание`, до 12 штук. Типы: `bool`, `int`, `text`, `secret` (в меню скрыт). Скрипт получает значения переменными `CFG_<КЛЮЧ>`, `bool` приходит как 1 или 0. Значения по умолчанию продублируйте в коде на случай запуска без бота.\n\nОкружение колонки: busybox, нет `curl` и `timeout`, сеть через `wget`. Бот показывает вывод и ждёт до 30 секунд (голосом 60), долгое запускайте в фоне.\n\nПовторная загрузка файла с тем же именем обновляет модуль, настройки сохраняются. Модули Heroku (Python) бот читает только ради названия, версии и описания: запустить их на колонке нельзя.";

pub fn upload_done_text(path: &str, size: usize, m: &zstate::modmeta::ModMeta, known: Option<&str>) -> String {
    let mut t = format!("✅ **Файл сохранён на колонке** ({} КБ)\n`{path}`", size.div_ceil(1024));
    if !m.is_empty() {
        t.push_str("\n\n");
        if m.name.is_empty() {
            t.push_str("🧩 **Модуль**");
        } else {
            t.push_str(&format!("🧩 **{}**", esc(&m.name)));
        }
        if !m.version.is_empty() {
            t.push_str(&format!(" {}", code(&format!("v{}", m.version))));
        }
        if !m.author.is_empty() {
            t.push_str(&format!("\n👤 {}", esc(&m.author)));
        }
        if !m.desc.is_empty() {
            t.push_str(&format!("\n{}", esc(&m.desc)));
        }
        if !m.words.is_empty() {
            t.push_str(&format!("\n🎙️ **Слова-триггеры:** {}", m.words.iter().map(|w| format!("`{w}`")).collect::<Vec<_>>().join(", ")));
        }
        if !m.cfg.is_empty() {
            t.push_str(&format!("\n🧩 **Конфиг:** {}", m.cfg.iter().map(|f| format!("`{}`", f.key)).collect::<Vec<_>>().join(", ")));
        }
        if !m.requires.is_empty() {
            t.push_str(&format!("\n📦 **Нужно:** {}", esc(&m.requires)));
        }
    }
    if m.heroku {
        t.push_str("\n\n⚠️ **Модуль для Heroku:** на колонке он не запустится (нужен рантайм Heroku). Бот прочитал только название, версию и описание.");
    }
    if let Some(v) = known {
        t.push_str(&format!("\n\n🔄 Такой модуль уже добавлен{}: его можно обновить, настройки сохранятся.", if v.is_empty() { String::new() } else { format!(" (версия {})", code(v)) }));
    }
    t.push_str("\n\nЧто дальше?");
    t
}

pub fn upload_done_rows(m: &zstate::modmeta::ModMeta, known: bool) -> Rows {
    let add = Cb(if known { "🔄 Обновить модуль" } else { "➕ В «Мои функции»" }, "up_add");
    if m.heroku {
        vec![vec![add]]
    } else {
        vec![vec![Cb("▶️ Запустить сейчас", "up_run"), add]]
    }
}

pub const SIREN_TEXT: &str = "🚨 **Кнопка громкой сирены**\n\nКнопка **«🚨 Активировать»** на колонке:\n• поставит громкость **100%**;\n• включит звук воздушной тревоги на повторе и попутно будет произносить голосовое предупреждение нарушителю;\n• включит индикатор в стиле полиции: красно-синий стробоскоп верхнего кольца и надпись `HELP` на часах (если есть экран).\n\nКнопка **«🔔 Только сирена»** делает то же, но без голосового предупреждения.\n\nКнопка **«⏹️ Стоп»** вернёт всё как было до активации: остановит звук, вернёт прежнюю громкость и уберёт индикацию.\n\nПо умолчанию доступна только владельцу и админам.";

pub fn siren_rows() -> Rows {
    vec![
        vec![Cb("🚨 Активировать", "siren_on"), Cb("🔔 Только сирена (без слов)", "siren_sound_only")],
        vec![Cb("⬅️ Назад", "nav_back"), Cb("⏹️ Стоп", "siren_off")],
    ]
}

pub fn terminal_text(model: &str, target: &str) -> String {
    format!(
        "💻 **Терминал Яндекс Станции (Root Shell)**\n\n\
         📻 **Устройство:** `{model}`\n\
         🌐 **IP Станции:** `{target}`\n\
         ⚡ **Привилегии:** `root` (полный доступ к Linux ОС)\n\n\
         💬 **Интерактивный чат-терминал АКТИВИРОВАН!**\n\
         Вы можете отправлять любые консольные команды прямо сюда в чат.\n\n\
         💡 **Примеры команд:**\n\
         • `fastfetch` — характеристики Станции\n\
         • `free -m` — использование ОЗУ\n\
         • `df -h` — свободное место на диске\n\
         • `uptime` — время работы без перезагрузки\n\
         • `ls -la /data/opt` — установленные скрипты\n\
         • `amixer` — состояние звукового чипа\n\
         • `cat /etc/os-release` — версия дистрибутива\n\n\
         *(Для выхода из режима терминала отправьте `/exit` или нажмите кнопку ниже)*"
    )
}

pub fn terminal_rows() -> Rows {
    vec![
        vec![Cb("📊 fastfetch", "term_exec_fastfetch"), Cb("💾 free -m", "term_exec_free")],
        vec![Cb("📦 df -h", "term_exec_df"), Cb("⏱️ uptime", "term_exec_uptime")],
        vec![Cb("📋 ps aux", "term_exec_ps"), Cb("🔊 amixer", "term_exec_amixer")],
        vec![Cb("📤 Загрузить свой скрипт", "action_upload_script"), Cb("✨ Мои функции", "menu_custom_actions")],
        vec![Cb("❌ Закрыть терминал", "menu_main")],
    ]
}

pub fn clean_ask_text(data_dir: &str) -> String {
    format!("🧹 **Очистка кэша**\n\nБудет очищено:\n• `/tmp`: временные файлы (кроме файлов самого бота)\n• `/data/tmp`\n• `{data_dir}/quasar/daemons_logs`: старые журналы `*.log.old`\n• кэш оперативной памяти\n\nНастройки, звуки и сам бот не затрагиваются.")
}

pub fn clean_ask_rows() -> Rows {
    vec![vec![Cb("🧹 Очистить", "cache_run")], vec![Cb("⬅️ Назад", "nav_back")]]
}

pub const SYSTEM_TEXT: &str = "⚡ **Система и Диагностика Станции**\nВыбери нужную операцию:";

pub fn system_rows() -> Rows {
    vec![
        vec![Cb("💻 Терминал Станции (Shell)", "menu_terminal")],
        vec![Cb("📊 Fastfetch (Характеристики)", "sys_fastfetch"), Cb("💾 Память и Диск (df / free)", "sys_storage")],
        vec![Cb("🌐 Проверка сети", "action_ping_test"), Cb("📊 Статус бота", "menu_status")],
        vec![Cb("🔄 Перезагрузить Станцию", "sys_reboot_ask")],
        vec![Cb("⬅️ В главное меню", "menu_main")],
    ]
}

/// Кнопки под результатом команды (строка «Назад» добавляется панелью).
pub fn term_result_rows(rerun_data: String) -> Vec<Vec<(String, String)>> {
    vec![vec![("🔄 Повторить".to_string(), rerun_data), ("📊 fastfetch".to_string(), "term_exec_fastfetch".to_string())]]
}

pub fn ping_rows() -> Rows {
    vec![vec![Cb("🔄 Повторить тест", "action_ping_test")]]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(rows: &Rows) -> String {
        rows.iter()
            .map(|r| {
                r.iter()
                    .map(|i| match i {
                        Cb(t, d) => format!("inline|{t}|{d}"),
                        Url(t, u) => format!("url|{t}|{u}"),
                    })
                    .collect::<Vec<_>>()
                    .join(" || ")
            })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n"
    }

    #[test]
    fn main_menu_after_owner_review() {
        let flat: Vec<&str> = main_rows().iter().flatten().filter_map(|i| if let Cb(_, d) = i { Some(*d) } else { None }).collect();
        // «Shell», «Загрузить скрипт» и «Проверка сети» переехали в «Систему»
        for gone in ["menu_terminal", "action_upload_script", "action_ping_test"] {
            assert!(!flat.contains(&gone), "{gone} должен быть только в «Системе»");
        }
        for stay in ["menu_sys", "action_clean_cache", "menu_audio", "menu_custom_actions", "menu_fake_ban", "menu_siren"] {
            assert!(flat.contains(&stay), "{stay}");
        }
        let sys: Vec<&str> = system_rows().iter().flatten().filter_map(|i| if let Cb(_, d) = i { Some(*d) } else { None }).collect();
        for need in ["menu_terminal", "action_ping_test", "sys_fastfetch", "menu_status", "sys_reboot_ask"] {
            assert!(sys.contains(&need), "{need}");
        }
        assert!(!sys.contains(&"action_upload_script"), "загрузка скрипта живёт в «Мои функции»");
        let cust: Vec<String> = custom_list_rows(&[], false).into_iter().flatten().map(|(_, d)| d).collect();
        assert!(cust.contains(&"action_upload_script".to_string()) && cust.contains(&"cust_add".to_string()));
        // для не-владельца строк про тему звуков и канал нет
        assert!(!main_text("М", "ip", false).contains("Тема звуков") && !main_text("М", "ip", false).contains("Канал"));
        assert!(main_text("М", "ip", true).contains("Тема звуков") && main_text("М", "ip", true).contains(CHANNEL));
        for d in ["menu_suggestion", "menu_sound_themes"] {
            assert!(owner_only(d), "{d}: идеи и звуковые темы только владельцу");
        }
    }

    #[test]
    fn spin_hidden_on_mini2() {
        let has = |rows: Rows| rows.iter().flatten().any(|i| matches!(i, Cb(_, "rgb_spin")));
        assert!(has(rgb_rows_for("Яндекс Станция Лайт 2")));
        assert!(!has(rgb_rows_for("Яндекс Станция Мини 2")));
        assert!(rgb_rows_for("Яндекс Станция Мини 2").iter().flatten().any(|i| matches!(i, Cb(_, "rgb_police"))));
    }

    #[test]
    fn cache_screen_lists_folders_and_has_clean_on_top() {
        let t = clean_ask_text("/bkupgrade/data");
        assert!(t.contains("/tmp") && t.contains("/data/tmp") && t.contains("/bkupgrade/data/quasar/daemons_logs") && t.contains(".log.old"));
        let r = clean_ask_rows();
        assert_eq!(r[0], vec![Cb("🧹 Очистить", "cache_run")]);
        assert_eq!(r.last().unwrap(), &vec![Cb("⬅️ Назад", "nav_back")]);
        assert!(is_ready("cache_run") && perm_for("cache_run") == Some(Perm::System));
    }

    #[test]
    fn board_remove_flow_texts() {
        assert!(board_remove_ask("fart").contains("удалится сам звуковой файл"));
        let r = board_remove_ask_rows(3);
        assert_eq!(r[0][0].1, "snd_rmok:3");
        let names: Vec<String> = ["a", "b"].iter().map(|s| s.to_string()).collect();
        assert!(board_remove_rows(&names, 0).iter().flatten().any(|(_, d)| d == "snd_rm:1"));
        let rows = board_rows(&names, 0, true);
        let flat: Vec<&str> = rows.iter().flatten().map(|(_, d)| d.as_str()).collect();
        assert!(flat.contains(&"snd_rmlist") && flat.contains(&"snd_retlist") && flat.contains(&"snd_add"));
        assert!(!board_rows(&names, 0, false).iter().flatten().any(|(_, d)| d == "snd_retlist"));
    }

    #[test]
    fn volume_and_hardware_menus_match_python() {
        let want = include_str!("../tests/fixtures/menus2_py.txt");
        let want_vol_hw: String = {
            // в эталоне Python ещё меню доступа: оно намеренно изменено (роли), сравниваем только неизменённые части
            let mut out = String::new();
            let mut keep = true;
            for l in want.lines() {
                if l.starts_with("## ") {
                    keep = !l.contains("get_access_menu");
                }
                if keep {
                    out.push_str(l);
                    out.push('\n');
                }
            }
            out
        };
        let got = format!("## get_volume_menu\n{}## get_hardware_health_menu\n{}", render(&volume_rows()), render(&hardware_rows()));
        assert_eq!(got.trim_end(), want_vol_hw.trim_end());
    }

    #[test]
    fn rgb_menu_matches_python_and_screen_has_no_presets() {
        let want = include_str!("../tests/fixtures/menus3_py.txt");
        let rgb_part: String = want.lines().skip_while(|l| !l.contains("get_rgb_menu")).take_while(|l| !l.contains("get_screen_menu")).map(|l| format!("{l}\n")).collect();
        assert_eq!(format!("## get_rgb_menu\n{}", render(&rgb_rows())).trim_end(), rgb_part.trim_end());
        let scr = render(&screen_rows(true));
        for gone in ["1337", "COOL", "2026", "HELP", "Кот", "Счастье", "uwu"] {
            assert!(!scr.contains(gone), "{gone}");
        }
        assert!(scr.contains("scr_custom") && scr.contains("scr_clear") && scr.contains("scr_bright_max"));
        assert_eq!(render(&screen_rows(false)), "inline|⬅️ В главное меню|menu_main\n");
        assert!(screen_text("Яндекс Станция Мини 2", false).contains("не найден"));
    }

    fn view(owner: bool) -> TimerView {
        TimerView { timer_left: None, alarm: None, ringing: false, tz_min: 240, tz_set: true, sound: "Звонок".into(), has_display: true, owner }
    }

    #[test]
    fn timer_screen_has_alarm_clock_and_timezone_only_for_owner() {
        let rows = timer_rows(&view(true));
        let all: Vec<&str> = rows.iter().flatten().map(|(_, d)| d.as_str()).collect();
        for need in ["tmr_60", "tmr_1800", "alm_set", "alm_sound", "alm_cancel", "tmr_stop", "alm_tz:60", "alm_tz:-60", "menu_main"] {
            assert!(all.contains(&need), "{need}");
        }
        let user_rows = timer_rows(&view(false));
        assert!(!user_rows.iter().flatten().any(|(_, d)| d.starts_with("alm_tz:")), "пояс только у владельца");
        let shown = grammers_client::parsers::parse_markdown_message(&crate::fmt::hard_breaks(&timer_text(&view(true)))).0;
        assert!(shown.contains("отправь:\n/alarm 10m \\ /alarm 30s."), "{shown:?}");
        assert!(!timer_text(&view(false)).contains("Часовой пояс") && timer_text(&view(true)).contains("GMT+4"));
        assert!(!all.contains(&"alm_stop"), "кнопка «выключить звук» только когда звонит");
        let mut v = view(true);
        v.ringing = true;
        assert_eq!(timer_rows(&v)[0][0].1, "alm_stop");
        v.timer_left = Some(125);
        v.alarm = Some(("07:30".into(), 3 * 3600 + 5 * 60));
        let t = timer_text(&v);
        assert!(t.contains("`2` мин `05` с") && t.contains("Будильник на 07:30") && t.contains("через 3 ч 05 мин") && t.contains("Сейчас звонит"));
        assert!(!timer_text(&view(true)).contains("Таймер идёт"));
        assert!(alarm_prompt(240).contains("GMT+4"));
    }

    #[test]
    fn sound_pickers_and_board_page_correctly() {
        let r = sounds_rows(true);
        assert!(r[0][0].0.starts_with("✅ ") && r[0][0].1 == "alm_def");
        assert!(sounds_rows(false)[0][0].0.starts_with("📞"));
        let flat: Vec<&str> = r.iter().flatten().map(|(_, d)| d.as_str()).collect();
        assert!(flat.contains(&"alm_pick:0") && flat.contains(&"alm_path") && flat.contains(&"alm_up"));
        let names: Vec<String> = (0..25).map(|i| format!("sound{i:02}")).collect();
        let rows = board_rows(&names, 1, false);
        let items: Vec<&str> = rows.iter().flatten().map(|(_, d)| d.as_str()).filter(|d| d.starts_with("snd_play:")).collect();
        assert_eq!(items.len(), 10);
        assert_eq!(items[0], "snd_play:10", "номер звука сквозной, не по странице");
        let nav = &rows[rows.len() - 3];
        assert_eq!(nav.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>(), vec!["◀️", "2/3", "▶️"]);
        assert!(board_rows(&names, 99, false).iter().flatten().any(|(_, d)| d == "snd_page:1"), "страница за краем приводится к последней");
        let last = board_rows(&[], 0, false);
        assert_eq!(last.len(), 2, "пустой список: «Стоп», «Добавить» и «Убрать»");
        let sel = paged_rows(&names, 0, Some("sound03"), |i| format!("alm_use:{i}"), |p| format!("alm_pick:{p}"));
        assert!(sel.iter().flatten().any(|(t, d)| t.starts_with("✅ ") && d == "alm_use:3"));
    }

    #[test]
    fn delete_list_roles_and_limits() {
        let u = Users { ids: vec![5, 7, 9], usernames: vec!["alice".into(), "boss".into()] };
        let a = Users { ids: vec![9], usernames: vec!["boss".into()] };
        let o = delete_list(&u, &a, 5, true);
        let flat: Vec<String> = o.iter().flatten().map(|(_, d)| d.clone()).collect();
        assert_eq!(flat, vec!["access_deladm:boss", "access_deladm:9", "access_del:alice", "access_del:7"]);
        let adm_view = delete_list(&u, &a, 5, false);
        let flat2: Vec<String> = adm_view.iter().flatten().map(|(_, d)| d.clone()).collect();
        assert_eq!(flat2, vec!["access_del:alice", "access_del:7"], "админов обычный админ не снимает");
        assert!(delete_list(&Users { ids: vec![5], usernames: vec![] }, &Users::default(), 5, true).is_empty());
        assert!("access_deladm:".len() + 32 <= 64, "самое длинное имя Telegram помещается");
    }

    #[test]
    fn permission_map_covers_dangerous_buttons() {
        use zstate::roles::Perm::*;
        for (d, p) in [("menu_terminal", Terminal), ("term_exec_df", Terminal), ("term_rerun:ls", Terminal), ("sys_reboot_confirm", Reboot), ("menu_siren", Siren), ("siren_on", Siren), ("siren_off", Siren), ("access_new", Access), ("menu_perms", Access), ("perm:user:volume", Access), ("menu_media", Media), ("media_play", Media), ("fb_now", FakeBan), ("menu_fake_ban", FakeBan), ("action_tts", Tts), ("action_ask_alice", AskAlice), ("action_voice_walkie", Walkie), ("access_del:5", Access), ("access_new:user", Access), ("menu_custom_actions", Custom), ("cust_voice", Custom), ("alm_set", Timer), ("tmr_60", Timer), ("vol_10", Volume), ("rgb_police", Rgb), ("scr_clear", Screen), ("menu_status", System), ("action_ping_test", Net), ("menu_hardware_health", Hardware)] {
            assert_eq!(perm_for(d), Some(p), "{d}");
        }
        for d in ["menu_main", "nav_back", "menu_access", "menu_workers", "wrk_del:0"] {
            assert_eq!(perm_for(d), None, "{d}");
        }
        assert_eq!(perm_for("snd_play:3"), Some(Soundboard));
        assert_eq!(perm_for("alm_up"), Some(Soundboard));
        assert_eq!(perm_for("alm_path"), Some(Custom));
        assert_eq!(extra_perm("vol_80"), Some(VolumeHigh));
        assert_eq!((extra_perm("vol_50"), extra_perm("vol_10"), extra_perm("menu_volume")), (None, None, None));
        for d in ["access_new:admin", "access_deladm:5", "menu_workers", "wrk_add", "alm_tz:60"] {
            assert!(owner_only(d), "{d}");
        }
        assert!(!owner_only("access_new:user") && !owner_only("menu_access") && !owner_only("menu_perms") && !owner_only("perm:user:volume"), "права пользователей может менять и админ (в своих пределах)");
    }

    #[test]
    fn workers_and_custom_screens() {
        let list = vec!["https://a.workers.dev".to_string(), "https://b.workers.dev".to_string()];
        let t = workers_text(&list, Some("✅ ok"));
        assert!(t.starts_with("✅ ok\n\n") && t.contains("1. `https://a.workers.dev`") && t.contains("2. `https://b.workers.dev`"));
        assert!(workers_text(&[], None).contains("не задано ни одного"));
        let rows = workers_rows(&list);
        assert_eq!(rows[0][0].1, "wrk_edit:0");
        assert_eq!(rows[1][1].1, "wrk_del:1");
        assert!(rows.last().unwrap().iter().any(|(_, d)| d == "wrk_add") && rows.last().unwrap().iter().any(|(_, d)| d == "wrk_test"));
        assert!(!workers_rows(&[]).last().unwrap().iter().any(|(_, d)| d == "wrk_test"));
        let mut acts = zstate::actions::defaults();
        assert_eq!(acts.len(), 1, "по умолчанию только Reboot");
        assert!(!acts[0].enabled);
        acts.push(zstate::actions::Action { id: "act_9".into(), title: "Свет".into(), cmd: "echo".into(), desc: String::new(), voice: vec![], silence: false, confirm: false, enabled: true, file: String::new(), version: String::new(), author: String::new(), cfg: vec![] });
        let rows = custom_list_rows(&acts, false);
        assert!(rows[0][0].0.starts_with("⚪ ") && !rows[1][0].0.starts_with("⚪"), "выключенный модуль отмечен");
        assert_eq!(rows[0][0].1, format!("exec_c:{}", acts[0].id));
        assert_eq!(rows[0][1].1, format!("cust_open:{}", acts[0].id));
        assert!(!rows.iter().flatten().any(|(_, d)| d == "cust_heard"), "«Что слышала колонка» убрана");
        let flat: Vec<&str> = rows.iter().flatten().map(|(_, d)| d.as_str()).collect();
        assert!(flat.contains(&"cust_add") && flat.contains(&"cust_voice") && !flat.contains(&"cust_heard"));
        assert!(rows.iter().flatten().any(|(t, _)| t.starts_with("🟢 Включить")));
        assert!(custom_list_rows(&acts, true).iter().flatten().any(|(t, _)| t.starts_with("🔴 Выключить")));
        let reboot = zstate::actions::reboot_action();
        let t = custom_open_text(&reboot);
        assert!(t.contains("`ребут`, `reboot`") && t.contains("sync; reboot") && t.contains("да (ответ Алисы не прозвучит)"));
        assert!(custom_open_rows(&reboot).iter().flatten().any(|(_, d)| d == &format!("cust_vw:{}", reboot.id)));
        assert!(t.contains("Модуль выключен") && custom_open_rows(&reboot)[0][0].0.starts_with("🟢 Включить"));
        assert!(custom_confirm_rows(&reboot)[0][0].1.starts_with("exec_ok:"));
    }

    #[test]
    fn volume_text_and_cancel() {
        assert!(volume_text(Some(60)).contains("`[██████░░░░]` **60%**"));
        assert!(volume_text(None).contains("**н/д**"));
        assert!(is_cancel("/Cancel") && is_cancel("Отмена") && !is_cancel("alex"));
    }

    #[test]
    fn callback_data_fit_telegram_limit() {
        for rows in [main_rows(), access_rows(Role::Owner), add_who_rows(true), terminal_rows(), system_rows(), ping_rows(), volume_rows(), hardware_rows(), reboot_rows(), rgb_rows(), screen_rows(true), siren_rows(), perms_rows()] {
            for it in rows.iter().flatten() {
                if let Cb(_, d) = it {
                    assert!(d.len() <= 64, "{d}");
                    assert!(!d.is_empty());
                }
            }
        }
        let mut v = view(true);
        v.ringing = true;
        let names: Vec<String> = (0..25).map(|i| format!("s{i}")).collect();
        for (_, d) in timer_rows(&v).iter().flatten().chain(sounds_rows(false).iter().flatten()).chain(board_rows(&names, 1, false).iter().flatten()).chain(workers_rows(&vec!["https://x.workers.dev".to_string(); 8]).iter().flatten()) {
            assert!(d.len() <= 64 && !d.is_empty(), "{d}");
        }
    }

    #[test]
    fn every_ready_button_is_routed() {
        for d in ["menu_main", "menu_terminal", "menu_sys", "menu_access", "action_ping_test", "sys_fastfetch", "sys_storage", "term_exec_df", "term_rerun:ls", "vol_65", "access_del:x", "sys_reboot_ask", "action_clean_cache", "menu_siren", "siren_on", "menu_custom_actions", "cust_voice", "menu_history", "hd_27.10.26", "hist_notify", "action_listen", "action_upload_script", "menu_suggestion", "up_run", "up_add", "snd_play:1", "snd_stop", "menu_audio", "exec_c:act_1", "exec_ok:act_1", "cust_open:act_1", "alm_set", "alm_snd:1", "wrk_edit:0", "menu_workers", "access_new:user", "perm_role:user", "perm:user:volume", "menu_perms"] {
            assert!(is_ready(d), "{d}");
        }
        // всё, что было в списке «ещё не перенесено», теперь перенесено
        for d in ["action_tts", "menu_fake_ban", "menu_media", "media_pause", "fb_auto", "action_ask_alice", "action_voice_walkie", "menu_sound_themes", "set_theme:retro", "theme_test"] {
            assert!(is_ready(d), "{d}");
        }
        for d in ["set_theme:retro", "theme_ask", "perm:admin:volume"] {
            assert!(d.starts_with("perm:admin") || owner_only(d), "{d}");
        }
        assert!(admins_only("snd_add") && admins_only("snd_rm:3") && admins_only("snd_ret:1") && admins_only("alm_up") && !admins_only("snd_play:1"));
    }

    #[test]
    fn access_text_lists_roles() {
        let u = Users { ids: vec![5, 7, 9], usernames: vec!["alice".into()] };
        let a = Users { ids: vec![9], usernames: vec![] };
        let t = access_text(&u, &a, 5, None);
        assert!(t.contains("🛡️ **Админы:**\n• ID: `9`") && t.contains("• @alice") && t.contains("• ID: `7`"));
        assert_eq!(t.matches("`9`").count(), 1, "админ не дублируется среди пользователей");
        assert!(!t.contains("• ID: `5`"));
        assert!(access_text(&Users::default(), &Users::default(), 5, None).contains("*(пока никого)*"));
        assert!(access_rows(Role::Owner).iter().flatten().any(|i| matches!(i, Cb(_, "menu_perms"))));
        assert!(access_rows(Role::Admin).iter().flatten().any(|i| matches!(i, Cb(_, "menu_perms"))));
        let user_rows: Vec<&str> = access_rows(Role::User).iter().flatten().filter_map(|i| if let Cb(_, d) = i { Some(*d) } else { None }).collect();
        assert!(!user_rows.contains(&"access_new") && !user_rows.contains(&"menu_perms") && !user_rows.contains(&"access_del_user"), "пользователь список только смотрит");
        assert_eq!(add_who_rows(false)[0].len(), 1, "админов назначает только владелец");
    }

    #[test]
    fn history_screens() {
        let dates = vec![("28.10.26".to_string(), 3), ("27.10.26".to_string(), 1)];
        let rows = history_rows(&dates, "28.10.26", false, true);
        assert_eq!(rows[0][0], ("📅 28.10.26 (Сегодня: 3)".to_string(), "hd_28.10.26".to_string()));
        assert_eq!(rows[0][1].0, "📅 27.10.26 (1)");
        let flat: Vec<&str> = rows.iter().flatten().map(|(_, d)| d.as_str()).collect();
        assert!(flat.contains(&"hist_notify") && flat.contains(&"hist_rec") && flat.contains(&"menu_history"));
        assert!(history_rows(&dates, "x", true, false).iter().flatten().any(|(t, _)| t == "🔔 Уведомления в чат: ВКЛ"));
        let e = |k: &str| zstate::history::Entry { time: "05:16:34".into(), user: "сколько времени".into(), alice: "пять часов".into(), kind: k.into() };
        let t = history_day_text("28.10.26", &[e("voice"), e("music")]);
        assert!(t.contains("Всего разговоров за день: **2**") && t.contains("`[05:16:34]` 🗣️ **Вы:** «сколько времени»\n└ 🟣 **Алиса:** «пять часов»") && t.contains("└ 🎵"));
        assert!(history_day_text("1.1.1", &[]).contains("не зафиксировано"));
        let many: Vec<_> = (0..200).map(|_| e("voice")).collect();
        let long = history_day_text("d", &many);
        assert!(long.chars().count() < 4000 && long.contains("показаны записи из 200"), "длинный день обрезается под лимит Telegram");
    }

    #[test]
    fn suggestion_and_upload_screens() {
        assert!(SUGGEST_TEXT.contains("15 звёзд") && SUGGEST_TEXT.contains("YandexRemoteSupport_bot"));
        assert!(suggest_rows().iter().flatten().all(|i| matches!(i, Url(..))));
        let none = zstate::modmeta::ModMeta::default();
        assert!(upload_done_text("/x/y.sh", 2049, &none, None).contains("(3 КБ)"));
        assert!(!upload_done_text("/x/y.sh", 1, &none, None).contains("🧩"), "без шапки карточки модуля нет");
        assert_eq!(upload_done_rows(&none, false)[0].len(), 2);
        let p = script_upload_prompt("my_bot");
        assert!(p.contains("custom_scripts") && p.contains("[тут](https://t.me/my_bot?start=module_example)"));
        assert!(script_upload_prompt("?").contains("кнопка ниже") && !script_upload_prompt("").contains("t.me"));
        assert_eq!(script_upload_rows()[0][0].1, "cust_example");
        assert_eq!(perm_for("cust_example"), Some(zstate::roles::Perm::Custom));
    }

    #[test]
    fn volume_method_switch_is_owner_only() {
        let owner = volume_rows_for(true, false);
        let other = volume_rows_for(false, true);
        assert_eq!(other.len(), volume_rows().len(), "у остальных экран как был");
        assert_eq!(owner.len(), other.len() + 1);
        assert!(matches!(owner[owner.len() - 2][0], Cb("🔕 Метод: тихий", "vol_mode")));
        assert!(matches!(volume_rows_for(true, true)[owner.len() - 2][0], Cb("🔔 Метод: штатный (как кнопки)", "vol_mode")));
        assert!(owner_only("vol_mode") && !owner_only("vol_65") && is_ready("vol_mode"));
    }

    #[test]
    fn module_buttons_are_gated_per_module() {
        use zstate::roles::ModPerm::{Cfg, Run};
        for (d, want) in [("exec_c:act_1", ("act_1", Run)), ("exec_ok:act_1", ("act_1", Run)), ("cust_open:act_1", ("act_1", Cfg)), ("cust_cf:act_1:2", ("act_1", Cfg)), ("cust_cfg:act_1", ("act_1", Cfg)), ("cust_del:act_1", ("act_1", Cfg)), ("cust_vw:act_1", ("act_1", Cfg)), ("cust_cmd:act_1", ("act_1", Cfg)), ("cust_en:act_1", ("act_1", Cfg)), ("cust_rst:act_1", ("act_1", Cfg))] {
            assert_eq!(module_gate(d), Some(want), "{d}");
        }
        for d in ["cust_voice", "cust_add", "cust_example", "menu_custom_actions", "up_add", "perm_mods:user", "pmod:user:act_1:run"] {
            assert_eq!(module_gate(d), None, "{d}");
        }
        assert!(is_ready("perm_mods:admin") && is_ready("pmod:user:act_1:cfg"));
        assert_eq!(perm_for("pmod:user:act_1:cfg"), Some(zstate::roles::Perm::Access));
        assert_eq!(perm_for("perm_mods:user"), Some(zstate::roles::Perm::Access));
        assert!(!owner_only("pmod:user:act_1:cfg"), "права пользователей может менять и админ");
    }

    #[test]
    fn module_list_hides_what_is_not_allowed() {
        let mut acts = zstate::actions::defaults();
        let mut b = acts[0].clone();
        b.id = "act_b".into();
        b.title = "Роутер".into();
        b.enabled = true;
        acts.push(b);
        let rows = custom_list_rows_for(&acts, false, |a| if a.id == "act_b" { (false, true) } else { (true, false) });
        assert_eq!(rows[0], vec![("⚪ 🔄 Reboot".to_string(), "exec_c:act_reboot".to_string())], "можно только запускать: без ⚙️");
        assert_eq!(rows[1], vec![("🔒 Роутер".to_string(), "cust_open:act_b".to_string())], "можно только настраивать: запуска нет");
        let none = custom_list_rows_for(&acts, false, |_| (false, false));
        assert!(!none.iter().flatten().any(|(_, d)| d.starts_with("exec_c:") || d.starts_with("cust_open:")), "закрытые модули не видны");
        assert!(none.iter().flatten().any(|(_, d)| d == "cust_add"), "кнопки добавления остаются");
        let t = perms_mods_text(Role::User, false, true);
        assert!(t.contains("выключены") && t.contains("Модулей пока нет"));
        assert!(!perms_mods_text(Role::Admin, true, false).contains("⚠️"));
    }

    #[test]
    fn word_tut_becomes_a_telegram_link() {
        use grammers_client::tl::enums::MessageEntity as ME;
        let (text, ents) = grammers_client::parsers::parse_markdown_message(&crate::fmt::hard_breaks(&script_upload_prompt("my_bot")));
        let units: Vec<u16> = text.encode_utf16().collect();
        let link = ents.iter().find_map(|e| match e {
            ME::TextUrl(u) => Some((String::from_utf16_lossy(&units[u.offset as usize..(u.offset + u.length) as usize]), u.url.clone())),
            _ => None,
        });
        assert_eq!(link, Some(("тут".to_string(), "https://t.me/my_bot?start=module_example".to_string())), "{text}");
    }

    #[test]
    fn module_card_shows_name_version_and_config() {
        use zstate::actions::ActionsFile;
        let m = zstate::modmeta::parse("# meta name: Роутер_1 *тест*\n# meta version: 2.0.1\n# meta developer: @RUIS_VlP\n# meta description: Описание со [скобками]\n# meta words: ребут роутера\n# cfg IP | text | 192.168.0.1 | IP роутера\n# cfg PASS | secret | | Пароль\n# cfg FAST | bool | yes | Быстро\n# requires: python3\n");
        let up = upload_done_text("/o/r.sh", 100, &m, None);
        assert!(up.contains("🧩 **Роутер\\_1 \\*тест\\***") && up.contains("`v2.0.1`") && up.contains("`ребут роутера`") && up.contains("`IP`, `PASS`, `FAST`") && up.contains("📦 **Нужно:** python3"), "{up}");
        let d = std::env::temp_dir().join(format!("zmenu-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        let _ = std::fs::remove_file(d.join("a.json"));
        let f = ActionsFile::new(d.join("a.json"));
        let id = f.install("/o/r.sh", "sh '/o/r.sh'", &m, "r.sh").unwrap().id;
        f.cfg_set(&id, 1, "секрет").unwrap();
        let a = f.get(&id).unwrap();
        let t = custom_open_text(&a);
        assert!(t.starts_with("⚙️ **Роутер\\_1 \\*тест\\*** `v2.0.1`\n👤 @RUIS\\_VlP"), "{t}");
        assert!(t.contains("Описание со \\[скобками\\]") && t.contains("🧩 **Конфиг:** `IP`, `PASS`, `FAST`"));
        let rows = custom_open_rows(&a);
        assert_eq!(rows[1][0].1, format!("cust_cfg:{id}"));
        let c = custom_cfg_text(&a);
        assert!(c.contains("Сейчас: `••••••`") && !c.contains("секрет") && c.contains("Сейчас: `192.168.0.1` *(по умолчанию)*") && c.contains("`вкл`"), "{c}");
        let rows = custom_cfg_rows(&a);
        assert_eq!(rows[0][0], ("✏️ IP: 192.168.0.1".to_string(), format!("cust_cf:{id}:0")));
        assert!(rows[1][0].0.starts_with("🔒 PASS") && rows[2][0].0.starts_with("✅ FAST"));
        assert!(rows.iter().flatten().all(|(_, d)| d.len() <= 64), "лимит данных кнопки Telegram");
        assert!(rows.last().unwrap().iter().any(|(_, d)| d == &format!("cust_open:{id}")));
        let p = cust_cfg_prompt(&a.title, &a.cfg[1]);
        assert!(p.contains("скрыт") && p.contains("`-`"), "{p}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn history_buttons_are_gated() {
        use zstate::roles::Perm::*;
        for (d, p) in [("menu_history", History), ("hd_28.10.26", History), ("hist_notify", History), ("action_listen", Listen), ("up_run", Custom), ("action_upload_script", Custom)] {
            assert_eq!(perm_for(d), Some(p), "{d}");
        }
    }
}
