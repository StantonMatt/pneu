//! Ephemeral SMS presentation and deliberately conservative one-time-code detection.
//! No message bodies or codes enter the transfer store or diagnostic output.
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

pub const MAX_AGE_MS: u64 = 120_000;
pub const CLEAR_AFTER_SECS: u64 = 60;

#[derive(Clone, PartialEq, Eq)]
pub struct Code {
    pub value: String,
    pub ranges: Vec<Range<usize>>,
}
fn fold(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            _ => c,
        })
        .filter(|c| !matches!(*c, '\u{0300}'..='\u{036f}'))
        .collect()
}
fn words(text: &str) -> Vec<String> {
    fold(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}
fn keyword(word: &str) -> bool {
    matches!(
        word,
        "codigo"
            | "cod"
            | "clave"
            | "contrasena"
            | "contraseña"
            | "pin"
            | "otp"
            | "token"
            | "verificacion"
            | "autenticacion"
            | "validacion"
            | "code"
            | "passcode"
            | "password"
            | "verification"
            | "one"
    )
}
fn amount(word: &str) -> bool {
    matches!(word, "clp" | "uf" | "pesos" | "puntos" | "pts" | "us")
}
fn fragment(word: &str) -> bool {
    matches!(
        word,
        "cuenta" | "tarjeta" | "card" | "account" | "nro" | "terminada" | "ending"
    )
}

/// A nearby account or card word makes a number part of that account, unless a
/// code word comes in between: "your account code is 482913".
fn after_fragment(left: &[String]) -> bool {
    let near = || left.iter().rev().take(3);
    near().take_while(|w| !keyword(w)).any(|w| fragment(w))
        || near().any(|w| matches!(w.as_str(), "postal" | "zip"))
}
/// "es"/"is" can introduce a code after longer wording than the usual 7 words.
fn introduced(left: &[String]) -> bool {
    left.last().is_some_and(|w| w == "es" || w == "is")
}
/// Words for codes that aren't sign-in codes: coupons, bookings, parcels.
fn other_code(word: &str) -> bool {
    matches!(
        word,
        "descuento"
            | "dcto"
            | "dscto"
            | "promo"
            | "promocion"
            | "cupon"
            | "oferta"
            | "ofertas"
            | "off"
            | "discount"
            | "coupon"
            | "sale"
            | "reserva"
            | "booking"
            | "reservation"
            | "vuelo"
            | "flight"
            | "seguimiento"
            | "tracking"
            | "pedido"
            | "orden"
            | "order"
            | "envio"
            | "patente"
    )
}
/// "24HRS", "5000CLP", "31DIC": a quantity or date, not a code.
fn unit(letters: &str) -> bool {
    amount(&letters.to_lowercase())
        || "HR HRS HORAS HOURS MIN MINS MINUTOS MINUTES SEG DIAS DAYS AM PM MB GB USD OFF CUOTAS \
            ENE JAN FEB MAR ABR APR MAY JUN JUL AGO AUG SEP OCT NOV DIC DEC"
            .split_whitespace()
            .any(|word| word == letters)
}

/// Exactly one distinct 4–8 digit candidate within six words of a code word.
/// Only when there is none: one 4–8 character mix of capitals and digits, then
/// one number that "es"/"is" introduces further away.
/// Scanning whole numeric expressions prevents recovering a suffix of a phone,
/// date, amount or RUT after rejecting its prefix.
pub fn detect(text: &str) -> Option<Code> {
    let (candidates, expressions) = code_candidates(text);
    let first = candidates.first()?.clone();
    if candidates.iter().any(|value| value != &first) {
        return None;
    }
    Some(Code {
        ranges: expressions
            .into_iter()
            .filter_map(|(value, range)| (value == first).then_some(range))
            .collect(),
        value: first,
    })
}

// Keep ambiguous notification masking subject to exactly the detector's
// keyword, numeric-expression and context exclusions.
fn code_candidates(text: &str) -> (Vec<String>, Vec<(String, Range<usize>)>) {
    let bytes = text.as_bytes();
    let all_words: Vec<_> = text
        .split_word_bound_indices()
        // Unicode keeps "código:ABC" as one word.
        .flat_map(|(at, w)| {
            w.split(':')
                .map(move |part| (at + part.as_ptr() as usize - w.as_ptr() as usize, part))
        })
        .filter(|(_, w)| w.chars().any(char::is_alphanumeric))
        .collect();
    let keys: Vec<usize> = all_words
        .iter()
        .enumerate()
        .filter_map(|(i, (_, w))| {
            let folded = fold(w);
            let postal = all_words
                .get(i.wrapping_sub(1))
                .is_some_and(|(_, s)| fold(s) == "postal")
                || all_words
                    .get(i + 1)
                    .is_some_and(|(_, s)| fold(s) == "postal");
            (keyword(&folded)
                && !postal
                && (folded != "one"
                    || all_words.get(i + 1).is_some_and(|(_, s)| fold(s) == "time")))
            .then_some(i)
        })
        .collect();
    if keys.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let mut candidates: Vec<String> = Vec::new();
    let mut distant = Vec::new();
    let mut expressions = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if !bytes[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        let mut segments = vec![i - start];
        let mut punctuation = false;
        while i + 1 < bytes.len()
            && matches!(bytes[i], b'-' | b' ' | b'.' | b',' | b'/' | b':')
            && bytes[i + 1].is_ascii_digit()
        {
            let separator = bytes[i];
            // A separated number that exceeds eight digits is a phone/amount,
            // not a smaller code followed by an unrelated suffix.
            punctuation |= matches!(separator, b'.' | b',' | b'/' | b':');
            i += 1;
            let part = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            segments.push(i - part);
        }
        let end = i;
        let raw = &text[start..end];
        let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
        expressions.push((digits.clone(), start..end));
        if !(4..=8).contains(&digits.len()) || segments.len() > 3 || punctuation {
            continue;
        }
        // Two short parts that form a day and month ("27-11") are a date, not a code.
        if segments.len() == 2 && segments[0] <= 2 && segments[1] <= 2 {
            let (a, b): (u32, u32) = (
                digits[..segments[0]].parse().unwrap_or(0),
                digits[segments[0]..].parse().unwrap_or(0),
            );
            let day_month = |d: u32, m: u32| (1..=31).contains(&d) && (1..=12).contains(&m);
            if day_month(a, b) || day_month(b, a) {
                continue;
            }
        }
        if raw.contains('-')
            && segments.len() == 3
            && ((segments[0] <= 2 && segments[1] <= 2 && matches!(segments[2], 2 | 4))
                || (segments[0] == 4 && segments[1] <= 2 && segments[2] <= 2))
        {
            continue;
        }
        let before = &text[..start];
        let after = &text[end..];
        let previous = before.trim_end();
        if previous.ends_with(['+', '*', '$', '€', '£', '#', '%', '°'])
            || after.trim_start().starts_with(['%', '$', '€', '£'])
        {
            continue;
        }
        let prev_char = before.chars().next_back();
        if prev_char.is_some_and(char::is_alphanumeric)
            || after.chars().next().is_some_and(char::is_alphabetic)
        {
            continue;
        }
        let left = words(before);
        let right = words(after);
        if left.last().is_some_and(|w| amount(w)) || right.first().is_some_and(|w| amount(w)) {
            continue;
        }
        if after_fragment(&left) {
            continue;
        }
        // A leading letter-prefix followed by '-' is accepted; numeric prefixes
        // have already been consumed as part of this expression.
        let position = all_words
            .iter()
            .position(|(at, w)| *at <= start && start < *at + w.len())
            .unwrap_or_else(|| all_words.iter().take_while(|(at, _)| *at < start).count());
        match keys.iter().map(|key| key.abs_diff(position)).min() {
            Some(0..=7) => candidates.push(digits),
            Some(8..=12) if introduced(&left) => distant.push(digits),
            _ => {}
        }
    }
    if candidates.is_empty() {
        for (value, range) in mixed_candidates(text, &all_words, &keys) {
            candidates.push(value.clone());
            expressions.push((value, range));
        }
    }
    if candidates.is_empty() {
        candidates = distant;
    }
    (candidates, expressions)
}

/// Standalone mixes of capitals and digits ("3KQWXB") near a code word. A bare
/// "código"/"code" also names coupons and bookings, so there it takes a message
/// without such words and a token that isn't a word plus a number ("VERANO20").
fn mixed_candidates(
    text: &str,
    all_words: &[(usize, &str)],
    keys: &[usize],
) -> Vec<(String, Range<usize>)> {
    let other = text.contains('%') || words(text).iter().any(|w| other_code(w));
    let mut found = Vec::new();
    for part in text.split(|c: char| c.is_whitespace() || ":,;()\"".contains(c)) {
        let token = part.trim_matches(|c: char| ".!?¡¿'«»“”".contains(c));
        let letters = token.trim_start_matches(|c: char| c.is_ascii_digit());
        if !(4..=8).contains(&token.len())
            || !token
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            || !token.bytes().any(|b| b.is_ascii_digit())
            || letters.is_empty()
            || (letters.len() < token.len() && unit(letters))
        {
            continue;
        }
        let start = token.as_ptr() as usize - text.as_ptr() as usize;
        let position = all_words.iter().take_while(|(at, _)| *at < start).count();
        let left = words(&text[..start]);
        let reach = if introduced(&left) { 12 } else { 7 };
        let mut near = keys
            .iter()
            .filter(|key| key.abs_diff(position) <= reach)
            .map(|key| fold(all_words[*key].1))
            .peekable();
        if near.peek().is_none() || after_fragment(&left) {
            continue;
        }
        let sign_in = near.any(|w| !matches!(w.as_str(), "codigo" | "cod" | "code"));
        let word_number = letters.len() == token.len()
            && letters
                .trim_end_matches(|c: char| c.is_ascii_digit())
                .bytes()
                .all(|b| b.is_ascii_uppercase());
        let refused = if sign_in {
            other && word_number
        } else {
            other || word_number
        };
        if !refused {
            found.push((token.to_owned(), start..start + token.len()));
        }
    }
    found
}

pub fn clean(text: &str) -> String {
    text.chars().filter(|c| (!c.is_control() || *c=='\n') && !matches!(*c,'\u{061c}'|'\u{200e}'|'\u{200f}'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')).collect()
}
pub fn masked(text: &str, code: Option<&Code>) -> String {
    let ambiguous_ranges;
    let ranges = if let Some(code) = code {
        &code.ranges
    } else {
        let (candidates, expressions) = code_candidates(text);
        ambiguous_ranges = expressions
            .into_iter()
            .filter_map(|(value, range)| candidates.contains(&value).then_some(range))
            .collect::<Vec<_>>();
        &ambiguous_ranges
    };
    text.char_indices()
        .map(|(at, c)| {
            if c.is_ascii_alphanumeric() && ranges.iter().any(|r| r.contains(&at)) {
                '•'
            } else {
                c
            }
        })
        .collect()
}
pub fn preview(text: &str) -> String {
    let mut result = String::new();
    let mut chars = 0;
    let mut lines = 1;
    for cluster in text.graphemes(true) {
        let count = cluster.chars().count();
        if chars + count > 300 || (cluster.contains('\n') && lines == 4) {
            result.push('…');
            break;
        }
        chars += count;
        if cluster.contains('\n') {
            lines += 1;
        }
        result.push_str(cluster);
    }
    result
}
pub fn fresh(received_at: u64, now: u64) -> bool {
    received_at <= now.saturating_add(60_000) && now.saturating_sub(received_at) < MAX_AGE_MS
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn approved_examples_and_chilean_exclusions() {
        for (text, expected) in [
            (
                "BancoEstado: Tu clave dinámica es 482913. No la compartas.",
                Some("482913"),
            ),
            (
                "Santander: Codigo de verificacion 7731-22. No lo compartas con nadie.",
                Some("773122"),
            ),
            ("Tu código de Uber es 1234.", Some("1234")),
            ("G-482913 is your Google verification code.", Some("482913")),
            (
                "Santander: Código 551204 para autorizar transferencia de $1.500.000 a cuenta *4321",
                Some("551204"),
            ),
            (
                "BancoEstado: Tu clave dinámica es 482913 y vence a las 14:35",
                Some("482913"),
            ),
            (
                "Banco de Chile: Compra por $45.990 con tarjeta terminada en 1234",
                None,
            ),
            ("Entel: Tienes 2500 puntos. Canjéalos en entel.cl", None),
            ("Tu código postal es 8320000", None),
            ("Te llamo a las 1530, mi clave del wifi es 12345678", None),
            ("Tu código es 4821 o 9921", None),
            ("Felicidades! Ganaste un premio, ingresa a bit.ly/x9", None),
            ("OTP 482 913", Some("482913")),
            ("Código 482913. Repito código 482913", Some("482913")),
            (
                "Código 482913 para entrar. No lo compartas con ninguna otra persona. Repito: 482913.",
                Some("482913"),
            ),
            ("Your Example account code is 482913", Some("482913")),
            (
                "Tu código para entrar en la app de Example es 482913",
                Some("482913"),
            ),
            (
                "Su código de verificación es 482913. El número de su solicitud es 1234567",
                Some("482913"),
            ),
            ("Zip code 9021045, your PIN is ready", None),
            ("Código de tarjeta terminada en 1234", None),
            ("Código de account ending in 1234", None),
            ("Código 2500 CLP", None),
            ("Código 2500$", None),
            ("Your code is 482913; expires 27-11.", Some("482913")),
            ("Your code is 48 29.", Some("4829")),
            ("Your code is 48-29.", Some("4829")),
            ("Código 2500 €", None),
            ("Código €2500", None),
            ("Código 2500 CLP para comprar", None),
            ("Código 2.500 pesos", None),
            ("Código $2500", None),
            ("Código 2500 puntos", None),
            ("Código 25.000", None),
            ("Código 12.345.678-9", None),
            ("Código 12-05-2026", None),
            ("Código 1-5-2026", None),
            ("Código 12-05-26", None),
            ("Código 1/5/2026", None),
            ("Código 12.05.26", None),
            ("Código 2026-5-1", None),
            ("Código 12/05", None),
            ("Código +56987654321", None),
            ("Código 987654321", None),
        ] {
            assert_eq!(
                detect(text).as_ref().map(|c| c.value.as_str()),
                expected,
                "{text}"
            );
        }
    }
    #[test]
    fn codes_mixing_capitals_and_digits_without_ordinary_words() {
        for (text, expected) in [
            ("Su código de validación es: 3KQWXB", Some("3KQWXB")),
            ("SII: su codigo de verificacion es HT7RWM.", Some("HT7RWM")),
            ("Código de verificación:RWMQT4", Some("RWMQT4")),
            ("Tu código de Uber es 7KP2QX", Some("7KP2QX")),
            ("K7P2QX is your verification code", Some("K7P2QX")),
            ("Clave dinámica 3KQWXB, vence en 15MIN", Some("3KQWXB")),
            (
                "Código de validación 3KQWXB. El número de su última solicitud es 1234567",
                Some("3KQWXB"),
            ),
            ("Usa tu código hasta el 31DIC", None),
            (
                "Código de verificación K7P2QX para tu pedido",
                Some("K7P2QX"),
            ),
            // A numeric code still wins over anything mixed.
            ("Compra en LOCAL24, tu clave es 482913", Some("482913")),
            ("Tu código 482913 vence en 15MIN", Some("482913")),
            ("Validación: 482913", Some("482913")),
            ("Tu clave es 3KQWXB o 7HTRWM", None),
            ("Usa el código VERANO20 en tu próxima compra", None),
            ("CYBER24: 20% con el código 2XCYBER", None),
            ("Tu código de reserva es X7K2QP", None),
            ("Código de seguimiento AB12CD34", None),
            ("Tu clave dinámica vence en 24HRS", None),
            ("Tu clave se activa a las 8:30PM", None),
            ("Clave de la cuenta AB12CD bloqueada", None),
            ("NO COMPARTAS TU CLAVE CON NADIE. BANCO", None),
            ("Tu clave está en https://sii.example/3KQWXB", None),
            ("Tu clave: 3kqwxb7", None),
            ("Nos vemos en la sala 3KQWXB", None),
        ] {
            let code = detect(text);
            assert_eq!(code.as_ref().map(|c| c.value.as_str()), expected, "{text}");
        }
        let text = "Su código de validación es: 3KQWXB";
        assert_eq!(
            masked(text, detect(text).as_ref()),
            "Su código de validación es: ••••••"
        );
        assert_eq!(
            masked("Tu clave es 3KQWXB o 7HTRWM", None),
            "Tu clave es •••••• o ••••••"
        );
    }
    #[test]
    fn ambiguous_candidates_are_masked_without_relaxing_detection() {
        for (text, expected) in [
            ("Tu código es 4821 o 9921", "Tu código es •••• o ••••"),
            ("OTP 7731-22 o 482 913", "OTP ••••-•• o ••• •••"),
            ("4821 o 9921", "4821 o 9921"),
            (
                "Código postal 8320000 o 1234567",
                "Código postal 8320000 o 1234567",
            ),
            (
                "Código 2500 CLP o tarjeta terminada en 1234",
                "Código 2500 CLP o tarjeta terminada en 1234",
            ),
            (
                "Código 12-05-2026 o +56987654321",
                "Código 12-05-2026 o +56987654321",
            ),
        ] {
            assert!(detect(text).is_none());
            assert_eq!(masked(text, None), expected);
        }
    }
    #[test]
    fn masking_sanitization_preview_and_expiry() {
        let text = "Código 7731-22";
        let code = detect(text).unwrap();
        assert_eq!(masked(text, Some(&code)), "Código ••••-••");
        let repeated =
            "Código 482913 para entrar. No lo compartas con ninguna otra persona. Repito: 482913.";
        let code = detect(repeated).unwrap();
        assert_eq!(code.ranges.len(), 2);
        assert!(!masked(repeated, Some(&code)).contains("482913"));
        assert_eq!(clean("Bank\u{202e}\u{0007}\nHello"), "Bank\nHello");
        assert_eq!(
            preview(&format!("{}👩‍👩‍👧‍👦", "x".repeat(299))),
            format!("{}…", "x".repeat(299))
        );
        assert!(!fresh(1, 120_001));
        assert!(fresh(2, 120_001));
    }
}

/// Deliberately redacted even if a prepared clipboard operation is diagnosed.
#[derive(Clone)]
pub struct SecretText(pub String, pub bool);
impl std::fmt::Debug for SecretText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretText([redacted])")
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub device: pneu_proto::Id,
    pub id: pneu_proto::Id,
}
#[derive(Default)]
pub(crate) struct State {
    pub messages: std::collections::VecDeque<(Target, pneu_proto::Sms)>,
    pub bursts: std::collections::HashMap<pneu_proto::Id, Burst>,
    /// Codes for `pneud sms-code`, recorded only while `agent_sms_codes` is on.
    pub agent_codes: std::collections::VecDeque<AgentCode>,
}
pub(crate) struct Burst {
    pub started: std::time::Instant,
    pub count: usize,
    pub senders: std::collections::BTreeSet<String>,
    pub notification: u32,
}
impl State {
    pub fn remember(&mut self, target: Target, sms: pneu_proto::Sms) -> bool {
        if self.messages.iter().any(|(old, _)| old == &target) {
            return false;
        }
        if self.messages.len() >= 256 {
            self.messages.pop_front();
        }
        self.messages.push_back((target, sms));
        true
    }
}

/// How long a recorded agent code stays readable after it reached this daemon.
pub const AGENT_CODE_TTL_MS: u64 = MAX_AGE_MS;
/// The longest `pneud sms-code --wait` the daemon honours.
pub const AGENT_CODE_MAX_WAIT_SECS: u64 = 300;
const AGENT_CODE_LIMIT: usize = 32;
/// Concurrent waiters, leaving most of the IPC server's slots for other clients.
pub const AGENT_CODE_MAX_WAITERS: usize = 8;

/// A detected one-time code kept in RAM only. `arrived_at` is this daemon's
/// clock when it accepted the SMS, never the phone's timestamp.
#[derive(Clone)]
pub struct AgentCode {
    pub device: pneu_proto::Id,
    pub code: String,
    pub sender: String,
    pub arrived_at: u64,
}
impl std::fmt::Debug for AgentCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AgentCode([redacted])")
    }
}
fn live(code: &AgentCode, now: u64) -> bool {
    now.saturating_sub(code.arrived_at) < AGENT_CODE_TTL_MS
}
impl State {
    pub fn record_agent_code(&mut self, code: AgentCode) {
        self.prune_agent_codes(code.arrived_at);
        if self.agent_codes.len() >= AGENT_CODE_LIMIT {
            self.agent_codes.pop_front();
        }
        self.agent_codes.push_back(code);
    }
    pub fn prune_agent_codes(&mut self, now: u64) {
        self.agent_codes.retain(|code| live(code, now));
    }
    /// Newest live code that arrived at or after `since`, optionally from a
    /// sender containing `sender` (case-insensitive), with the number of
    /// distinct code values that match. Reading never consumes.
    pub fn agent_code(
        &mut self,
        since: u64,
        sender: Option<&str>,
        now: u64,
    ) -> Option<(AgentCode, usize)> {
        self.prune_agent_codes(now);
        let wanted = sender.map(str::to_lowercase);
        let matching: Vec<_> = self
            .agent_codes
            .iter()
            .filter(|code| code.arrived_at >= since)
            .filter(|code| {
                wanted
                    .as_deref()
                    .is_none_or(|wanted| code.sender.to_lowercase().contains(wanted))
            })
            .collect();
        let distinct = matching
            .iter()
            .map(|code| code.code.as_str())
            .collect::<std::collections::HashSet<_>>()
            .len();
        let newest = matching.into_iter().max_by_key(|code| code.arrived_at)?;
        Some((newest.clone(), distinct))
    }
}

/// The outcome of one `pneud sms-code` request.
#[derive(Debug)]
pub enum AgentCodeReply {
    /// The newest matching code and the number of distinct matching values.
    Code(AgentCode, usize),
    Off,
    /// No match; how many SMS of any kind the phone got since then and passed on.
    Timeout(usize),
}

/// Wakes `pneud sms-code` waiters and bounds how many may wait at once.
#[derive(Default)]
pub(crate) struct AgentWaiters {
    pub arrived: tokio::sync::Notify,
    active: std::sync::atomic::AtomicUsize,
}
pub(crate) struct AgentWaitSlot<'a>(&'a AgentWaiters);
impl AgentWaiters {
    pub fn enter(&self) -> Option<AgentWaitSlot<'_>> {
        use std::sync::atomic::Ordering;
        self.active
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| {
                (n < AGENT_CODE_MAX_WAITERS).then_some(n + 1)
            })
            .ok()
            .map(|_| AgentWaitSlot(self))
    }
}
#[cfg(test)]
impl AgentWaiters {
    pub fn waiting(&self) -> usize {
        self.active.load(std::sync::atomic::Ordering::SeqCst)
    }
}
impl Drop for AgentWaitSlot<'_> {
    fn drop(&mut self) {
        self.0
            .active
            .fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

#[cfg(test)]
mod agent_code_tests {
    use super::*;
    fn code(device: u8, code: &str, sender: &str, arrived_at: u64) -> AgentCode {
        AgentCode {
            device: pneu_proto::Id::from_bytes([device; 16]),
            code: code.into(),
            sender: sender.into(),
            arrived_at,
        }
    }
    #[test]
    fn agent_codes_filter_since_sender_newest_and_expire() {
        let mut state = State::default();
        let base = 1_000_000;
        state.record_agent_code(code(1, "111111", "BancoEstado", base));
        state.record_agent_code(code(1, "222222", "Google", base + 10));
        state.record_agent_code(code(1, "333333", "bancoestado", base + 20));
        let get = |state: &mut State, since, sender: Option<&str>, now| {
            state.agent_code(since, sender, now).map(|(c, _)| c.code)
        };
        assert_eq!(get(&mut state, base, None, base + 30).as_deref(), Some("333333"));
        assert_eq!(get(&mut state, base + 21, None, base + 30), None);
        assert_eq!(get(&mut state, base + 20, None, base + 30).as_deref(), Some("333333"));
        assert_eq!(get(&mut state, 0, Some("GOOG"), base + 30).as_deref(), Some("222222"));
        assert_eq!(get(&mut state, 0, Some("Banco"), base + 30).as_deref(), Some("333333"));
        assert_eq!(get(&mut state, base + 1, Some("Bancoestado"), base + 30).as_deref(), Some("333333"));
        assert_eq!(get(&mut state, 0, Some("Entel"), base + 30), None);
        // Reading does not consume: a second caller gets the same code.
        assert_eq!(get(&mut state, 0, None, base + 30).as_deref(), Some("333333"));
        // Eligible for under 120 s after desktop arrival, then pruned.
        assert_eq!(
            get(&mut state, 0, Some("Google"), base + 10 + AGENT_CODE_TTL_MS - 1).as_deref(),
            Some("222222")
        );
        assert_eq!(get(&mut state, 0, Some("Google"), base + 10 + AGENT_CODE_TTL_MS), None);
        assert_eq!(state.agent_codes.len(), 1);
        assert_eq!(get(&mut state, 0, None, base + 20 + AGENT_CODE_TTL_MS), None);
        assert!(state.agent_codes.is_empty());
        assert_eq!(format!("{:?}", code(1, "482913", "Bank", 1)), "AgentCode([redacted])");
    }
    #[test]
    fn agent_code_count_is_distinct_values_after_since_and_sender() {
        let mut state = State::default();
        let base = 1_000_000;
        state.record_agent_code(code(1, "999999", "Bank", base - 5));
        state.record_agent_code(code(1, "111111", "Bank", base));
        state.record_agent_code(code(1, "111111", "Bank", base + 1));
        let count = |state: &mut State, since, sender: Option<&str>| {
            state.agent_code(since, sender, base + 10).map(|(c, n)| (c.code, n))
        };
        // The same code received twice counts once; earlier codes don't count.
        assert_eq!(count(&mut state, base, None), Some(("111111".into(), 1)));
        state.record_agent_code(code(1, "222222", "Google", base + 2));
        assert_eq!(count(&mut state, base, None), Some(("222222".into(), 2)));
        assert_eq!(count(&mut state, base, Some("bank")), Some(("111111".into(), 1)));
        assert_eq!(count(&mut state, base, Some("google")), Some(("222222".into(), 1)));
        assert_eq!(count(&mut state, 0, None), Some(("222222".into(), 3)));
    }
    #[test]
    fn agent_codes_are_bounded_and_waiters_are_capped() {
        let mut state = State::default();
        for n in 0..100 {
            state.record_agent_code(code(1, &format!("{:06}", n), "Bank", 1_000 + n));
        }
        assert_eq!(state.agent_codes.len(), AGENT_CODE_LIMIT);
        assert_eq!(state.agent_code(0, None, 2_000).unwrap().0.code, "000099");
        let waiters = AgentWaiters::default();
        let slots: Vec<_> = (0..AGENT_CODE_MAX_WAITERS)
            .map(|_| waiters.enter().expect("slot"))
            .collect();
        assert!(waiters.enter().is_none());
        drop(slots);
        assert!(waiters.enter().is_some());
    }
}
