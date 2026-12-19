//! Домены Cloudflare-запаса из tg-ws-proxy (закодированы, как в оригинале: сдвиг букв на число букв в имени).

const ENC: [&str; 20] = [
    "virkgj.com", "vmmzovy.com", "mkuosckvso.com", "zaewayzmplad.com", "twdmbzcm.com", "awzwsldi.com", "clngqrflngqin.com",
    "tjacxbqtj.com", "bxaxtxmrw.com", "dmohrsgmohcrwb.com", "vwbmtmoi.com", "khgrre.com", "ulihssf.com", "tmhqsdqmfpmk.com",
    "xwuwoqbm.com", "orgcnunpj.com", "zhkuldz.com", "zypoljnslxa.com", "efabnxaowuzs.com", "zaftuzsftqdq.com",
];

pub fn decode(s: &str) -> String {
    let Some(p) = s.strip_suffix(".com") else { return s.to_string() };
    let n = p.chars().filter(|c| c.is_ascii_alphabetic()).count() as i32;
    let mut out: String = p
        .chars()
        .map(|c| {
            if c.is_ascii_alphabetic() {
                let base = if c > '`' { b'a' } else { b'A' } as i32;
                (((c as i32 - base - n).rem_euclid(26)) + base) as u8 as char
            } else {
                c
            }
        })
        .collect();
    out.push_str(".co.uk");
    out
}

pub fn default_domains() -> Vec<String> {
    ENC.iter().map(|d| decode(d)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_like_python() {
        // эталон посчитан оригинальной _dd из tg-ws-proxy
        let want = include_str!("../tests/cf_domains_py.txt");
        assert_eq!(default_domains().join("\n") + "\n", want);
    }
}
