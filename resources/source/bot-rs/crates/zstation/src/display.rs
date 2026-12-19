//! Подсветка и экран колонки: команды светодиодов и надписи на часах.
use crate::system::opt_dir;

/// Сегменты 7-сегментного индикатора для символа (как CHAR_MAP в Python-версии).
fn segments(c: char) -> &'static str {
    match c {
        '0' => "ABCDEF", '1' => "BC", '2' => "ABGED", '3' => "ABCDG", '4' => "FGBC", '5' => "AFGCD",
        '6' => "AFGECD", '7' => "ABC", '8' => "ABCDEFG", '9' => "ABCDFG",
        'A' => "ABCEFG", 'B' => "CDEFG", 'C' => "ADEF", 'D' => "BCDEG", 'E' => "ADEFG", 'F' => "AEFG",
        'G' => "AFGCD", 'H' => "BCEFG", 'I' => "BC", 'J' => "BCD", 'K' => "CEFG", 'L' => "DEF",
        'M' => "CEG", 'N' => "CEG", 'O' => "ABCDEF", 'P' => "ABEFG", 'Q' => "ABCFG", 'R' => "EG",
        'S' => "AFGCD", 'T' => "DEFG", 'U' => "BCDEF", 'V' => "CDE", 'W' => "CDE", 'X' => "CEFG",
        'Y' => "BCDFG", 'Z' => "ABGED", '-' => "G", '_' => "D",
        _ => "",
    }
}

/// Команда вывода до 4 символов на часы.
pub fn screen_text_cmd(text: &str) -> String {
    let opt = opt_dir();
    let padded: Vec<char> = text.to_uppercase().chars().chain("    ".chars()).take(4).collect();
    let mut segs = Vec::new();
    for (pos, ch) in padded.iter().enumerate() {
        for s in segments(*ch).chars() {
            segs.push(format!("{s}{pos}"));
        }
    }
    if segs.is_empty() {
        format!("sh {opt}/led_helper.sh clear")
    } else {
        format!("sh {opt}/led_helper.sh show {}", segs.join(" "))
    }
}

pub fn led(args: &str) -> String {
    format!("sh {}/led_helper.sh {args}", opt_dir())
}

pub fn rgb(args: &str) -> String {
    format!("sh {}/rgb_effects.sh {args}", opt_dir())
}

/// Цвет кнопки RGB: значения R G B как у Python-версии.
pub fn rgb_color(name: &str) -> Option<&'static str> {
    Some(match name {
        "red" => "255 0 0",
        "green" => "0 255 0",
        "blue" => "0 0 255",
        "purple" => "180 0 255",
        "orange" => "255 80 0",
        "cyan" => "0 255 255",
        "pink" => "255 20 147",
        "white" => "255 255 255",
        _ => return None,
    })
}

