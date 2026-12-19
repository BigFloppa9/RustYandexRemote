//! Возможности конкретной колонки (как «профиль модели» в Python-версии): чего нет у железа,
//! того нет в меню, а код такой функции на колонку не отправляется.
use zstate::roles::Perm;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caps {
    /// Есть светодиодный экран/часы (в `/sys/class/leds` есть сегменты часов).
    pub display: bool,
    /// Эффект подсветки «Спин» работает (на Мини 2 нет).
    pub spin: bool,
    /// На колонке есть ffmpeg: без него нельзя перекодировать голосовые и чужие звуки, поэтому «Отправить звук» и рация не показываются.
    pub ffmpeg: bool,
}

impl Caps {
    /// Определяется один раз при запуске: по модели и по реальным светодиодам колонки.
    pub async fn probe(model: &str) -> Caps {
        let by_model = zstation::system::has_screen(model);
        let leds = zstation::shell::run_sh("ls -d /sys/class/leds/*clockA0 2>/dev/null | head -n 1", 5).await;
        Caps { display: by_model && leds.out.lines().any(|l| l.trim().starts_with('/')), spin: !model.contains("Мини 2"), ffmpeg: zstation::audio::ffmpeg_path().is_some() }
    }

    /// Кнопка с такими данными требует экрана.
    fn needs_display(data: &str) -> bool {
        data == "menu_screen" || data.starts_with("scr_")
    }

    /// Кнопка требует перекодирования звука.
    fn needs_ffmpeg(data: &str) -> bool {
        matches!(data, "snd_add" | "alm_up" | "action_voice_walkie")
    }

    pub fn supports(&self, data: &str) -> bool {
        (self.display || !Self::needs_display(data)) && (self.spin || data != "rgb_spin") && (self.ffmpeg || !Self::needs_ffmpeg(data))
    }

    pub fn supports_perm(&self, p: Perm) -> bool {
        (self.display || p != Perm::Screen) && (self.ffmpeg || p != Perm::Walkie)
    }

    pub fn describe(&self) -> String {
        format!("экран: {}; ffmpeg: {}", if self.display { "есть" } else { "нет (раздел скрыт, команды на экран не отправляются)" }, if self.ffmpeg { "есть" } else { "нет (рация, «Добавить звук» и загрузка звука будильника скрыты)" })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_functions_vanish_without_display() {
        let none = Caps { display: false, spin: true, ffmpeg: true };
        let full = Caps { display: true, spin: true, ffmpeg: true };
        for d in ["menu_screen", "scr_custom", "scr_clear", "scr_bright_max"] {
            assert!(!none.supports(d) && full.supports(d), "{d}");
        }
        for d in ["menu_timer", "menu_rgb", "siren_on", "menu_main", "tmr_60", "vol_10"] {
            assert!(none.supports(d), "{d}");
        }
        assert!(!Caps { display: true, spin: false, ffmpeg: true }.supports("rgb_spin") && full.supports("rgb_spin"), "«Спин» только там, где работает");
        let mute = Caps { ffmpeg: false, ..full };
        for d in ["snd_add", "alm_up", "action_voice_walkie"] {
            assert!(!mute.supports(d) && full.supports(d), "{d}");
        }
        assert!(mute.supports("snd_play:1") && mute.supports("action_tts") && !mute.supports_perm(Perm::Walkie) && mute.supports_perm(Perm::Soundboard));
        assert!(!none.supports_perm(Perm::Screen) && none.supports_perm(Perm::Siren) && full.supports_perm(Perm::Screen));
    }
}
