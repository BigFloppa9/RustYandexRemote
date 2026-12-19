//! Оформление текста: Telethon сохранял одиночные переводы строк, а CommonMark-парсер grammers их теряет
//! (мягкий перенос выбрасывается). Поэтому одиночный перевод строки вне блока кода превращается в жёсткий (`\` в конце строки).
use grammers_client::message::InputMessage;
use grammers_client::parsers::parse_markdown_message;
use grammers_client::tl::{self, enums::MessageEntity as ME};

fn is_fence(line: &str) -> bool {
    line.trim_start().starts_with("```")
}

/// Строка, которую markdown принял бы за пункт списка, цитату или заголовок: «1. », «2) », «- », «+ », «> », «# ». Знак экранируется,
/// иначе парсер съедает номер, а `\` жёсткого переноса перед пунктом остаётся в тексте буквально.
fn escape_block_start(line: &str) -> String {
    let t = line.trim_start();
    let indent = &line[..line.len() - t.len()];
    let digits = t.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 && digits <= 9 {
        let rest = &t[digits..];
        if rest.starts_with(". ") || rest.starts_with(") ") {
            return format!("{indent}{}\\{rest}", &t[..digits]);
        }
    }
    if ["- ", "+ ", "> ", "# "].iter().any(|m| t.starts_with(m)) {
        return format!("{indent}\\{t}");
    }
    line.to_string()
}

pub fn hard_breaks(text: &str) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out = String::with_capacity(text.len() + 16);
    let mut in_fence = false;
    for (i, line) in lines.iter().enumerate() {
        let fence_line = is_fence(line);
        if in_fence || fence_line {
            out.push_str(line);
        } else {
            out.push_str(&escape_block_start(line));
        }
        if fence_line {
            in_fence = !in_fence;
        }
        if i + 1 == lines.len() {
            break;
        }
        let next = lines[i + 1];
        // жёсткий перенос только между двумя непустыми строками обычного текста
        let plain = !in_fence && !fence_line && !line.trim().is_empty() && !next.trim().is_empty() && !is_fence(next);
        if plain {
            out.push('\\');
        }
        out.push('\n');
    }
    out
}

/// Метки спойлера: markdown в grammers его не знает, поэтому текст под спойлером оборачивается в эти два служебных символа,
/// а `md()` превращает их в настоящий спойлер Telegram. Каждая метка занимает одну единицу UTF-16.
const SP_OPEN: char = '\u{E000}';
const SP_CLOSE: char = '\u{E001}';

/// Спрятать текст под спойлер (открывается нажатием).
pub fn spoiler(s: &str) -> String {
    format!("{SP_OPEN}{s}{SP_CLOSE}")
}

macro_rules! span {
    ($e:expr, $($v:ident),*) => {
        match $e {
            $(ME::$v(x) => Some((&mut x.offset, &mut x.length)),)*
            _ => None,
        }
    };
}

/// Убирает метки спойлера, пересчитывает смещения остальных элементов разметки и добавляет спойлеры.
fn apply_spoilers(text: String, mut ents: Vec<ME>) -> (String, Vec<ME>) {
    if !text.contains(SP_OPEN) {
        return (text, ents);
    }
    let (mut out, mut pos, mut marks, mut opens, mut ranges) = (String::with_capacity(text.len()), 0i32, Vec::<i32>::new(), Vec::<i32>::new(), Vec::<(i32, i32)>::new());
    for c in text.chars() {
        if c == SP_OPEN || c == SP_CLOSE {
            if c == SP_OPEN {
                opens.push(pos);
            } else if let Some(o) = opens.pop() {
                ranges.push((o, pos));
            }
            marks.push(pos);
        } else {
            out.push(c);
        }
        pos += c.len_utf16() as i32;
    }
    let map = |o: i32| o - marks.iter().filter(|m| **m < o).count() as i32;
    for e in ents.iter_mut() {
        if let Some((off, len)) = span!(e, Bold, Italic, Underline, Strike, Code, Pre, TextUrl, Spoiler, Blockquote, MentionName) {
            let (a, b) = (map(*off), map(*off + *len));
            (*off, *len) = (a, b - a);
        }
    }
    for (o, c) in ranges {
        ents.push(tl::types::MessageEntitySpoiler { offset: map(o), length: c - o - 1 }.into());
    }
    (out, ents)
}

/// Сообщение с markdown-разметкой, сохранёнными переводами строк и спойлерами.
pub fn md(text: &str) -> InputMessage {
    let (t, e) = parse_markdown_message(&hard_breaks(text));
    let (t, e) = apply_spoilers(t, e);
    InputMessage::new().text(t).fmt_entities(e)
}

#[cfg(test)]
mod tests {
    use super::*;
    use grammers_client::parsers::parse_markdown_message;

    fn shown(s: &str) -> String {
        parse_markdown_message(&hard_breaks(s)).0
    }

    #[test]
    fn single_newlines_survive() {
        assert_eq!(shown("a\nb\n\nc"), "a\nb\n\nc");
        assert_eq!(shown("🌡️ **T:** `1`\n⚡ **F:** `2`\n📈 **L:** `3`"), "🌡️ T: 1\n⚡ F: 2\n📈 L: 3");
    }

    #[test]
    fn without_the_fix_lines_would_merge() {
        // это поведение, из-за которого на скриншоте строки склеились
        assert_eq!(parse_markdown_message("a\nb").0, "ab");
    }

    #[test]
    fn code_blocks_keep_their_lines_and_no_stray_backslashes() {
        let t = "💻 `cmd`\n\n```text\nline1\nline2\n```";
        let s = shown(t);
        assert!(s.contains("line1\nline2"), "{s:?}");
        assert!(!s.contains('\\'), "{s:?}");
        let t2 = "head\n```text\nx\n```";
        assert!(!shown(t2).contains('\\'));
        assert!(!hard_breaks("```text\na\nb\n```").contains('\\'));
    }

    #[test]
    fn numbered_lines_keep_their_numbers_and_no_stray_backslash() {
        let s = shown("▶️ **Как работает:**\n1. Первое.\n2. Второе.\n- тире\n\n3) скобка");
        assert_eq!(s, "▶️ Как работает:\n1. Первое.\n2. Второе.\n- тире\n\n3) скобка");
        assert!(!s.contains('\\'));
        // в блоке кода ничего не экранируется
        assert_eq!(hard_breaks("```text\n1. a\n```"), "```text\n1. a\n```");
    }

    #[test]
    fn spoiler_hides_only_its_text_and_keeps_other_formatting_in_place() {
        let (t, e) = parse_markdown_message(&hard_breaks(&format!("📡 **Статус:** `Онлайн` ({})\n🔔 **Тема:** `Оригинал`", spoiler("192.168.0.229:5555"))));
        let (t, e) = apply_spoilers(t, e);
        assert_eq!(t, "📡 Статус: Онлайн (192.168.0.229:5555)\n🔔 Тема: Оригинал");
        let u16s: Vec<u16> = t.encode_utf16().collect();
        let cut = |o: i32, l: i32| String::from_utf16(&u16s[o as usize..(o + l) as usize]).unwrap();
        let mut seen = Vec::new();
        for x in &e {
            match x {
                ME::Spoiler(s) => seen.push(("спойлер", cut(s.offset, s.length))),
                ME::Bold(s) => seen.push(("жирный", cut(s.offset, s.length))),
                ME::Code(s) => seen.push(("код", cut(s.offset, s.length))),
                _ => {}
            }
        }
        assert!(seen.contains(&("спойлер", "192.168.0.229:5555".to_string())), "{seen:?}");
        assert!(seen.contains(&("жирный", "Статус:".to_string())) && seen.contains(&("жирный", "Тема:".to_string())), "{seen:?}");
        assert!(seen.contains(&("код", "Онлайн".to_string())) && seen.contains(&("код", "Оригинал".to_string())), "{seen:?}");
        assert!(!t.contains('\u{E000}') && !t.contains('\u{E001}'));
    }

    #[test]
    fn last_line_and_empty_input() {
        assert_eq!(hard_breaks(""), "");
        assert_eq!(hard_breaks("one"), "one");
        assert_eq!(hard_breaks("a\n"), "a\n");
    }
}
