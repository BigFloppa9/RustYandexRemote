//! Запись звука с микрофонов колонки: сведение многоканального wav в один канал для отправки в чат.
//! Логика Python-версии (`record_room_mono`): среднее двух первых каналов, без первых 0,6 с (щелчок включения),
//! без постоянной составляющей, громкость до 95% от максимума.

/// Параметры и данные PCM16 из wav (`arecord`). Размер блока `data` в заголовке может быть неверным, тогда берётся всё до конца файла.
struct Pcm<'a> {
    channels: usize,
    rate: u32,
    data: &'a [u8],
}

fn parse(raw: &[u8]) -> Option<Pcm<'_>> {
    if raw.len() < 44 || &raw[..4] != b"RIFF" || &raw[8..12] != b"WAVE" {
        return None;
    }
    let (mut i, mut fmt) = (12, None);
    while i + 8 <= raw.len() {
        let size = u32::from_le_bytes(raw[i + 4..i + 8].try_into().ok()?) as usize;
        let body = i + 8;
        match &raw[i..i + 4] {
            b"fmt " if body + 16 <= raw.len() => {
                let f = &raw[body..body + 16];
                let (tag, ch, rate, bits) = (u16::from_le_bytes([f[0], f[1]]), u16::from_le_bytes([f[2], f[3]]), u32::from_le_bytes([f[4], f[5], f[6], f[7]]), u16::from_le_bytes([f[14], f[15]]));
                if (tag != 1 && tag != 0xFFFE) || bits != 16 || ch == 0 {
                    return None;
                }
                fmt = Some((ch as usize, rate));
            }
            b"data" => {
                let (channels, rate) = fmt?;
                let end = if size == 0 || body.saturating_add(size) > raw.len() { raw.len() } else { body + size };
                return Some(Pcm { channels, rate, data: &raw[body..end] });
            }
            _ => {}
        }
        i = body.checked_add(size + (size & 1))?;
    }
    None
}

/// Сведение в моно (wav PCM16). `None`, если файл не wav 16 бит или в нём нет ни одного кадра.
pub fn mono_from_wav(raw: &[u8]) -> Option<Vec<u8>> {
    let p = parse(raw)?;
    let frame = p.channels * 2;
    let frames = p.data.len() / frame;
    if frames == 0 {
        return None;
    }
    let s = |f: usize, c: usize| i16::from_le_bytes([p.data[f * frame + c * 2], p.data[f * frame + c * 2 + 1]]) as f32 / 32768.0;
    let second = if p.channels > 1 { 1 } else { 0 };
    let mut mono: Vec<f32> = (0..frames).map(|f| (s(f, 0) + s(f, second)) / 2.0).collect();
    let skip = (p.rate as f32 * 0.6) as usize;
    if mono.len() > (p.rate as f32 * 0.7) as usize {
        mono.drain(..skip);
    }
    let mean = mono.iter().sum::<f32>() / mono.len() as f32;
    mono.iter_mut().for_each(|x| *x -= mean);
    let peak = mono.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    if peak > 0.0001 {
        mono.iter_mut().for_each(|x| *x = *x / peak * 0.95);
    }
    let data: Vec<u8> = mono.iter().flat_map(|x| ((x * 32767.0).round() as i16).to_le_bytes()).collect();
    let mut out = Vec::with_capacity(44 + data.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&p.rate.to_le_bytes());
    out.extend_from_slice(&(p.rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&data);
    Some(out)
}

/// Команда записи на колонке: скрипт `record_helper.sh` кладёт wav в `/tmp/rec_room.wav`.
pub fn record_cmd(opt: &str, secs: u32) -> String {
    format!("sh {opt}/record_helper.sh {secs} /tmp/rec_room.wav")
}

pub const RECORD_FILE: &str = "/tmp/rec_room.wav";

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(channels: u16, rate: u32, frames: &[Vec<i16>], data_size_field: Option<u32>) -> Vec<u8> {
        let data: Vec<u8> = frames.iter().flat_map(|f| f.iter().flat_map(|s| s.to_le_bytes())).collect();
        let mut v = b"RIFF".to_vec();
        v.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        v.extend_from_slice(b"WAVEfmt ");
        v.extend_from_slice(&16u32.to_le_bytes());
        v.extend_from_slice(&1u16.to_le_bytes());
        v.extend_from_slice(&channels.to_le_bytes());
        v.extend_from_slice(&rate.to_le_bytes());
        v.extend_from_slice(&(rate * channels as u32 * 2).to_le_bytes());
        v.extend_from_slice(&(channels * 2).to_le_bytes());
        v.extend_from_slice(&16u16.to_le_bytes());
        v.extend_from_slice(b"data");
        v.extend_from_slice(&data_size_field.unwrap_or(data.len() as u32).to_le_bytes());
        v.extend_from_slice(&data);
        v
    }

    fn samples(out: &[u8]) -> Vec<i16> {
        out[44..].chunks(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect()
    }

    #[test]
    fn eight_channels_mix_two_first_normalize_and_cut_start() {
        let rate = 1000;
        // 2 секунды: канал 0 и 1 несут синус-подобный меандр со смещением, остальные шум, который не должен попасть в сумму
        let frames: Vec<Vec<i16>> = (0..2000).map(|i| { let v = if (i / 10) % 2 == 0 { 3000 } else { -1000 }; let mut f = vec![v, v, 9999, 9999, 9999, 9999, 9999, 9999]; f[0] = v; f }).collect();
        let out = mono_from_wav(&wav(8, rate, &frames, None)).unwrap();
        assert_eq!(&out[..4], b"RIFF");
        let s = samples(&out);
        assert_eq!(s.len(), 2000 - 600, "первые 0,6 с вырезаны");
        let peak = s.iter().map(|x| x.abs()).max().unwrap();
        assert!((peak as f32 - 0.95 * 32767.0).abs() < 40.0, "пик {peak}");
        let mean = s.iter().map(|x| *x as f64).sum::<f64>() / s.len() as f64;
        assert!(mean.abs() < 100.0, "постоянная составляющая убрана: {mean}");
    }

    #[test]
    fn wrong_size_field_and_short_clips_and_bad_files() {
        let frames: Vec<Vec<i16>> = (0..300).map(|i| vec![(i % 50) as i16 * 100, 0]).collect();
        let out = mono_from_wav(&wav(2, 1000, &frames, Some(0x7fff_ffff))).unwrap();
        assert_eq!(samples(&out).len(), 300, "короткая запись не режется; размер из заголовка не верим");
        assert_eq!(mono_from_wav(b"not a wav at all, definitely not a wave file!!!!!!!!"), None);
        assert_eq!(mono_from_wav(&wav(2, 1000, &[], None)), None);
        let silent: Vec<Vec<i16>> = (0..100).map(|_| vec![0, 0]).collect();
        assert!(samples(&mono_from_wav(&wav(2, 1000, &silent, None)).unwrap()).iter().all(|x| *x == 0), "тишина остаётся тишиной");
        let mono_in: Vec<Vec<i16>> = (0..100).map(|i| vec![(i * 100) as i16]).collect();
        assert!(mono_from_wav(&wav(1, 1000, &mono_in, None)).is_some(), "один канал тоже годится");
    }

    #[test]
    fn record_command() {
        assert_eq!(record_cmd("/bkupgrade/data/opt", 10), "sh /bkupgrade/data/opt/record_helper.sh 10 /tmp/rec_room.wav");
    }
}
