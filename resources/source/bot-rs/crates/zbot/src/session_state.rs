//! Состояние обновлений Telegram между запусками бота: после перезапуска (или пока колонка была выключена)
//! бот получает пропущенные сообщения, например накопившиеся `/start`, и отвечает на них одним экраном.
//! Хранится только счётчики (`pts`, `qts`, `date`, `seq`, каналы), ключей и сообщений в файле нет.
use grammers_session::types::{ChannelState, UpdatesState};
use std::path::Path;

pub fn render(s: &UpdatesState) -> String {
    let channels: Vec<[i64; 2]> = s.channels.iter().map(|c| [c.id, c.pts as i64]).collect();
    serde_json::json!({ "pts": s.pts, "qts": s.qts, "date": s.date, "seq": s.seq, "channels": channels }).to_string()
}

pub fn parse(text: &str) -> Option<UpdatesState> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let n = |k: &str| v.get(k).and_then(|x| x.as_i64()).and_then(|x| i32::try_from(x).ok());
    let st = UpdatesState {
        pts: n("pts")?,
        qts: n("qts")?,
        date: n("date")?,
        seq: n("seq")?,
        channels: v.get("channels").and_then(|c| c.as_array()).map(|a| a.iter().filter_map(|p| Some(ChannelState { id: p.get(0)?.as_i64()?, pts: i32::try_from(p.get(1)?.as_i64()?).ok()? })).collect()).unwrap_or_default(),
    };
    // нулевое состояние ничего не говорит: Telegram выдаст текущее само
    (st.pts > 0).then_some(st)
}

pub fn load(path: &Path) -> Option<UpdatesState> {
    parse(&std::fs::read_to_string(path).ok()?)
}

pub fn save(path: &Path, s: &UpdatesState) {
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, render(s)).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_roundtrip_and_garbage() {
        let s = UpdatesState { pts: 100, qts: 2, date: 1_800_000_000, seq: 7, channels: vec![ChannelState { id: 5, pts: 9 }] };
        assert_eq!(parse(&render(&s)), Some(s));
        assert_eq!(parse("{не json"), None);
        assert_eq!(parse(r#"{"pts":0,"qts":0,"date":0,"seq":0}"#), None, "пустое состояние не используется");
        assert_eq!(parse(r#"{"pts":1,"qts":0,"date":3}"#), None, "неполное состояние отбрасывается");
        let p = std::env::temp_dir().join(format!("zstate-{}.json", std::process::id()));
        let s2 = UpdatesState { pts: 5, qts: 0, date: 6, seq: 0, channels: vec![] };
        save(&p, &s2);
        assert_eq!(load(&p), Some(s2));
    }
}
