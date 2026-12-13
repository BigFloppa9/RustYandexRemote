//! The 2.7 local helper: typed station intents, a safe calculator and a reference lookup.
//! It is not a cloud Alice impersonation.
use crate::{
    errors::{BotError, BotResult},
    Luna,
};
use regex::Regex;
use std::{sync::OnceLock, time::Duration};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Num {
    Int(i128),
    Float(f64),
}

impl Num {
    fn float(self) -> f64 {
        match self {
            Num::Int(n) => n as f64,
            Num::Float(f) => f,
        }
    }
    fn magnitude_ok(self, limit: f64) -> bool {
        self.float().abs() <= limit
    }
}

struct Parser<'a> {
    input: &'a [u8],
    at: usize,
    nodes: usize,
}

struct Invalid;

impl Parser<'_> {
    fn skip(&mut self) {
        while self.input.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
    }
    fn peek(&mut self) -> Option<u8> {
        self.skip();
        self.input.get(self.at).copied()
    }
    fn expression(&mut self) -> Result<Num, Invalid> {
        let mut left = self.term()?;
        while let Some(op @ (b'+' | b'-')) = self.peek() {
            self.at += 1;
            self.nodes += 2;
            let right = self.term()?;
            left = apply(op, left, right)?;
        }
        Ok(left)
    }
    fn term(&mut self) -> Result<Num, Invalid> {
        let mut left = self.unary()?;
        while let Some(op @ (b'*' | b'/' | b'%')) = self.peek() {
            self.at += 1;
            if self.peek() == Some(op) && op != b'%' || self.peek() == Some(b'*') {
                return Err(Invalid); // power and floor division are not allowed
            }
            self.nodes += 2;
            let right = self.unary()?;
            left = apply(op, left, right)?;
        }
        Ok(left)
    }
    fn unary(&mut self) -> Result<Num, Invalid> {
        match self.peek() {
            Some(op @ (b'+' | b'-')) => {
                self.at += 1;
                self.nodes += 2;
                let value = self.unary()?;
                Ok(if op == b'-' {
                    match value {
                        Num::Int(n) => Num::Int(-n),
                        Num::Float(f) => Num::Float(-f),
                    }
                } else {
                    value
                })
            }
            _ => self.atom(),
        }
    }
    fn atom(&mut self) -> Result<Num, Invalid> {
        match self.peek() {
            Some(b'(') => {
                self.at += 1;
                let value = self.expression()?;
                if self.peek() != Some(b')') {
                    return Err(Invalid);
                }
                self.at += 1;
                Ok(value)
            }
            Some(c) if c.is_ascii_digit() || c == b'.' => {
                let start = self.at;
                while self
                    .input
                    .get(self.at)
                    .is_some_and(|c| c.is_ascii_digit() || *c == b'.')
                {
                    self.at += 1;
                }
                let token =
                    std::str::from_utf8(&self.input[start..self.at]).map_err(|_| Invalid)?;
                self.nodes += 1;
                let value = if token.contains('.') {
                    if token.matches('.').count() != 1 || token == "." {
                        return Err(Invalid);
                    }
                    Num::Float(token.parse().map_err(|_| Invalid)?)
                } else {
                    if token.len() > 1 && token.starts_with('0') && token.bytes().any(|c| c != b'0')
                    {
                        return Err(Invalid);
                    }
                    Num::Int(token.parse().map_err(|_| Invalid)?)
                };
                if value.magnitude_ok(1e12) {
                    Ok(value)
                } else {
                    Err(Invalid)
                }
            }
            _ => Err(Invalid),
        }
    }
}

fn apply(op: u8, left: Num, right: Num) -> Result<Num, Invalid> {
    let result = match (op, left, right) {
        (b'+', Num::Int(a), Num::Int(b)) => Num::Int(a.checked_add(b).ok_or(Invalid)?),
        (b'-', Num::Int(a), Num::Int(b)) => Num::Int(a.checked_sub(b).ok_or(Invalid)?),
        (b'*', Num::Int(a), Num::Int(b)) => Num::Int(a.checked_mul(b).ok_or(Invalid)?),
        (b'%', Num::Int(a), Num::Int(b)) => {
            if b == 0 {
                return Err(Invalid);
            }
            Num::Int(a.rem_euclid(b) + if b < 0 && a.rem_euclid(b) != 0 { b } else { 0 })
        }
        (b'/', a, b) => {
            if b.float() == 0.0 {
                return Err(Invalid);
            }
            Num::Float(a.float() / b.float())
        }
        (op, a, b) => {
            let (x, y) = (a.float(), b.float());
            Num::Float(match op {
                b'+' => x + y,
                b'-' => x - y,
                b'*' => x * y,
                _ => {
                    if y == 0.0 {
                        return Err(Invalid);
                    }
                    let m = x - y * (x / y).floor();
                    if m != 0.0 && (m < 0.0) != (y < 0.0) {
                        m + y
                    } else {
                        m
                    }
                }
            })
        }
    };
    if result.magnitude_ok(1e15) {
        Ok(result)
    } else {
        Err(Invalid)
    }
}

fn python_float(value: f64) -> String {
    let abs = value.abs();
    if abs != 0.0 && abs < 1e-4 {
        let text = format!("{value:e}");
        return match text.split_once("e-") {
            Some((mantissa, exponent)) if exponent.len() == 1 => format!("{mantissa}e-0{exponent}"),
            _ => text,
        };
    }
    format!("{value:?}")
}

/// Evaluate +, -, *, /, % with parentheses and Python-compatible limits and formatting.
pub fn calculate(text: &str) -> Option<String> {
    let mut parser = Parser {
        input: text.as_bytes(),
        at: 0,
        nodes: 1,
    };
    let value = parser.expression().ok()?;
    if parser.peek().is_some() || parser.nodes > 40 {
        return None;
    }
    Some(match value {
        Num::Int(n) => n.to_string(),
        Num::Float(f) => python_float(f),
    })
}

fn pattern(cell: &'static OnceLock<Regex>, source: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(source).expect("static pattern"))
}

fn random_below(n: u8) -> u8 {
    let limit = 255 - (255 % n);
    loop {
        let byte = uuid::Uuid::new_v4().as_bytes()[0];
        if byte < limit {
            return byte % n;
        }
    }
}

pub async fn answer(client: &Luna, timezone: &str, question: &str) -> BotResult<String> {
    if question.is_empty() || question.chars().count() > 1000 {
        return Err(BotError::invalid("/ask текст — до 1000 символов"));
    }
    static GREETING: OnceLock<Regex> = OnceLock::new();
    static VOLUME: OnceLock<Regex> = OnceLock::new();
    static PREFIX: OnceLock<Regex> = OnceLock::new();
    static EXPRESSION: OnceLock<Regex> = OnceLock::new();
    let lowered = question.to_lowercase();
    let query = pattern(&GREETING, r"^алиса[,!\s]*")
        .replace(&lowered, "")
        .trim()
        .to_owned();
    if let Some(found) = pattern(
        &VOLUME,
        r"^(?:(?:установи |сделай )?громкость\s*(?:на\s*)?(\d+))$",
    )
    .captures(&query)
    {
        let mut percent: u64 = found[1]
            .parse()
            .map_err(|_| BotError::invalid("Громкость: целое число 0–100"))?;
        if percent <= 10 {
            percent *= 10;
        }
        let percent = u8::try_from(percent)
            .ok()
            .filter(|p| *p <= 100)
            .ok_or_else(|| BotError::invalid("Громкость: целое число 0–100"))?;
        let result = client.set_volume(percent).await?;
        return Ok(format!("Громкость: {result}%."));
    }
    if matches!(query.as_str(), "стоп" | "тишина" | "выключи звук" | "пауза")
    {
        client.stop_audio().await?;
        return Ok("Запрошена остановка звуков бота.".into());
    }
    let zone: chrono_tz::Tz = timezone.parse().unwrap_or(chrono_tz::UTC);
    let now = chrono::Utc::now().with_timezone(&zone);
    if query.contains("сколько времени") || query.contains("который час") {
        return Ok(now.format("Время хоста: %H:%M, %Z.").to_string());
    }
    if query.contains("дат") && query.contains("какая") {
        return Ok(now.format("%Y-%m-%d").to_string());
    }
    if query.contains("кубик") {
        return Ok(format!("Кубик: {}.", random_below(6) + 1));
    }
    if query.contains("монет") {
        return Ok(if random_below(2) == 0 {
            "Орёл"
        } else {
            "Решка"
        }
        .into());
    }
    if matches!(query.as_str(), "привет" | "здравствуй") {
        return Ok("Здравствуйте! Я локальный помощник бота. Могу изменить громкость, назвать время, посчитать пример и найти статью в энциклопедии.".into());
    }
    let expression = pattern(&PREFIX, r"^(?:сколько будет|посчитай|вычисли)\s*")
        .replace(&query, "")
        .trim_end_matches(['?', ' '])
        .to_owned();
    if pattern(&EXPRESSION, r"^[\d\s()+*/%.\-]+$").is_match(&expression) {
        return calculate(&expression)
            .ok_or_else(|| BotError::invalid("Не удалось вычислить пример"));
    }
    if query.contains("подсветку") {
        let off = query.contains("выключ") || query.contains("погаси");
        client
            .led("ring", if off { None } else { Some("#6E00F0") })
            .await?;
        return Ok("Подсветка: команда выполнена.".into());
    }
    encyclopedia(question).await
}

async fn encyclopedia(question: &str) -> BotResult<String> {
    let unavailable = || {
        BotError::unavailable("Энциклопедия недоступна; управление станцией работает независимо")
    };
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .user_agent("YandexStationTelegramBot/3.0")
        .build()
        .map_err(|_| unavailable())?;
    let response = http
        .get("https://ru.wikipedia.org/w/api.php")
        .query(&[
            ("action", "query"),
            ("generator", "search"),
            ("gsrsearch", question),
            ("gsrlimit", "1"),
            ("prop", "extracts"),
            ("exintro", "1"),
            ("explaintext", "1"),
            ("exchars", "1000"),
            ("format", "json"),
        ])
        .send()
        .await
        .map_err(|_| unavailable())?;
    if !response.status().is_success() || response.content_length().is_some_and(|n| n > 128 * 1024)
    {
        return Err(unavailable());
    }
    let body = response.bytes().await.map_err(|_| unavailable())?;
    if body.len() > 128 * 1024 {
        return Err(unavailable());
    }
    let value: serde_json::Value = serde_json::from_slice(&body).map_err(|_| unavailable())?;
    let page = value
        .pointer("/query/pages")
        .and_then(|p| p.as_object())
        .and_then(|p| p.values().next());
    let extract = page
        .and_then(|p| p.get("extract"))
        .and_then(|e| e.as_str())
        .unwrap_or("")
        .trim();
    if extract.is_empty() {
        return Ok("В энциклопедии не найден ответ. Попробуйте уточнить вопрос.".into());
    }
    let page = page.ok_or_else(unavailable)?;
    let title = page
        .get("title")
        .and_then(|t| t.as_str())
        .ok_or_else(unavailable)?;
    let id = page
        .get("pageid")
        .and_then(|i| i.as_i64())
        .ok_or_else(unavailable)?;
    let extract: String = extract.chars().take(1000).collect();
    Ok(format!(
        "{title}\n{extract}\nhttps://ru.wikipedia.org/?curid={id}"
    ))
}

#[cfg(test)]
mod tests {
    use super::calculate;

    #[test]
    fn calculator_matches_python_reference_results() {
        for (input, expected) in [
            ("2+2", Some("4")),
            ("2 + 3 * 4", Some("14")),
            ("(1+2)*3", Some("9")),
            ("10/4", Some("2.5")),
            ("6/3", Some("2.0")),
            ("7%3", Some("1")),
            ("-7%3", Some("2")),
            ("7.5%2", Some("1.5")),
            ("2*(3+4)*5", Some("70")),
            ("0.1+0.2", Some("0.30000000000000004")),
            ("1/3", Some("0.3333333333333333")),
            ("100000*100000", Some("10000000000")),
            ("1000000000000*1000000000000", None),
            ("-(-3)", Some("3")),
            ("+5", Some("5")),
            ("5.", Some("5.0")),
            (".5*2", Some("1.0")),
            ("1/0", None),
            ("2**3", None),
            ("1//2", None),
            ("00", Some("0")),
            ("007", None),
            ("1.2.3", None),
            ("((((((((((((1))))))))))))", Some("1")),
            ("1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1", None),
            ("0.00001*1", Some("1e-05")),
            ("1/100000", Some("1e-05")),
            ("123456789012*1.5", Some("185185183518.0")),
            ("1000000000001", None),
        ] {
            assert_eq!(calculate(input).as_deref(), expected, "{input}");
        }
    }
}
