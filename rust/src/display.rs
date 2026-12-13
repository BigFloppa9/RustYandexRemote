//! Build four-digit frames solely from topology returned by LUNA.
use crate::Error;
use std::collections::{BTreeMap, HashSet};

/// Named screen presets; any other text is shown as typed.
pub fn preset(name: &str) -> Option<&'static str> {
    Some(match name {
        "1337" => "1337",
        "2026" => "2026",
        "cool" => "COOL",
        "help" => "HELP",
        "cat" => " CAt",
        "uwu" => "U U ",
        _ => return None,
    })
}

fn glyph(c: char) -> Option<&'static str> {
    Some(match c {
        '0' => "ABCDEF",
        '1' => "BC",
        '2' => "ABGED",
        '3' => "ABCDG",
        '4' => "FGBC",
        '5' => "AFGCD",
        '6' => "AFGECD",
        '7' => "ABC",
        '8' => "ABCDEFG",
        '9' => "ABCDFG",
        ' ' => "",
        '-' => "G",
        'C' => "ADEF",
        'O' => "ABCDEF",
        'L' => "DEF",
        'H' => "BCEFG",
        'E' => "ADEFG",
        'P' => "ABEFG",
        'U' => "BCDEF",
        'A' => "ABCEFG",
        't' => "DEFG",
        'u' => "CDE",
        _ => return None,
    })
}

pub fn segment_frame(
    text: &str,
    brightness: u8,
    available: &[String],
) -> Result<BTreeMap<String, u8>, Error> {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() || chars.len() > 4 || chars.iter().any(|c| glyph(*c).is_none()) {
        return Err(Error::Input);
    }
    let names: HashSet<&str> = available.iter().map(String::as_str).collect();
    let start = (0..=1)
        .find(|base| {
            (*base..*base + 4).all(|i| {
                "ABCDEFG"
                    .chars()
                    .all(|p| names.contains(format!("{p}{i}").as_str()))
            })
        })
        .ok_or(Error::Capability)?;
    let mut frame = BTreeMap::new();
    for (offset, c) in chars.iter().enumerate() {
        let index = start + 4 - chars.len() + offset;
        for segment in glyph(*c).ok_or(Error::Input)?.chars() {
            let name = format!("{segment}{index}");
            if !names.contains(name.as_str()) {
                return Err(Error::Capability);
            }
            frame.insert(name, brightness);
        }
    }
    Ok(frame)
}
