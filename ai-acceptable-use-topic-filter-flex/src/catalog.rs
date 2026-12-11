// Copyright 2026 The ai-acceptable-use-topic-filter authors. Licensed under Apache-2.0.
//! Tier 1: deterministic, in-gateway topic matching. No egress, no model, no regex engine.
//!
//! Text and catalogue terms are normalised the same way:
//! lowercase → accent fold (ä→a, ß→ss, …) → zero-width/soft-hyphen removal →
//! leetspeak fold inside mixed tokens (p0rn → porn) → split on non-alphanumerics →
//! runs of ≥3 single letters are joined ("p o r n" → "porn").
//!
//! Term syntax: `word` whole word · `word*` prefix · `*word` suffix · `*word*` substring
//! (needed for German/Nordic compounds: Sturmgewehr, Kriegsverbrechen). Phrases are
//! consecutive tokens; wildcards are allowed on the first/last token only.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Block,
    Flag,
    Log,
}

impl Action {
    pub fn parse(s: Option<&str>) -> Action {
        match s.unwrap_or("block") {
            "flag" => Action::Flag,
            "log" => Action::Log,
            _ => Action::Block,
        }
    }
    /// Severity order used to pick the overall decision.
    pub fn rank(&self) -> u8 {
        match self {
            Action::Block => 3,
            Action::Flag => 2,
            Action::Log => 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Request,
    Response,
    Both,
}

impl Scope {
    pub fn parse(s: Option<&str>) -> Scope {
        match s.unwrap_or("both") {
            "request" => Scope::Request,
            "response" => Scope::Response,
            _ => Scope::Both,
        }
    }
    pub fn covers(&self, dir: Dir) -> bool {
        matches!(
            (self, dir),
            (Scope::Both, _) | (Scope::Request, Dir::Request) | (Scope::Response, Dir::Response)
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Request,
    Response,
}

impl Dir {
    pub fn as_str(&self) -> &'static str {
        match self {
            Dir::Request => "request",
            Dir::Response => "response",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TokPat {
    s: String,
    /// `*` before the token: match as suffix.
    lead_wild: bool,
    /// `*` after the token: match as prefix.
    trail_wild: bool,
}

impl TokPat {
    fn matches(&self, t: &str) -> bool {
        match (self.lead_wild, self.trail_wild) {
            (false, false) => t == self.s,
            (false, true) => t.starts_with(&self.s),
            (true, false) => t.ends_with(&self.s),
            (true, true) => t.contains(&self.s),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Term {
    raw: String,
    toks: Vec<TokPat>,
}

impl Term {
    /// Returns None for terms that normalise to nothing or are too weak to be safe
    /// (a lone wildcard token shorter than 3 characters would match almost everything).
    pub fn compile(raw: &str) -> Option<Term> {
        let trimmed = raw.trim();
        let lead = trimmed.starts_with('*');
        let trail = trimmed.ends_with('*') && trimmed.len() > 1;
        let core = trimmed.trim_matches('*');
        let toks = tokens(core);
        if toks.is_empty() {
            return None;
        }
        let n = toks.len();
        let pats: Vec<TokPat> = toks
            .into_iter()
            .enumerate()
            .map(|(i, s)| TokPat {
                s,
                lead_wild: lead && i == 0,
                trail_wild: trail && i == n - 1,
            })
            .collect();
        if pats.len() == 1
            && (pats[0].lead_wild || pats[0].trail_wild)
            && pats[0].s.chars().count() < 3
        {
            return None;
        }
        Some(Term {
            raw: trimmed.to_string(),
            toks: pats,
        })
    }

    pub fn raw(&self) -> &str {
        &self.raw
    }

    /// All match spans [start, end) in the token stream.
    fn spans(&self, text: &[String]) -> Vec<(usize, usize)> {
        let n = self.toks.len();
        let mut out = Vec::new();
        if text.len() < n {
            return out;
        }
        for i in 0..=(text.len() - n) {
            if self
                .toks
                .iter()
                .enumerate()
                .all(|(k, p)| p.matches(&text[i + k]))
            {
                out.push((i, i + n));
            }
        }
        out
    }
}

#[derive(Clone, Debug)]
pub struct Topic {
    pub id: String,
    pub label: String,
    pub description: String,
    pub action: Action,
    pub scope: Scope,
    pub terms: Vec<Term>,
    pub except: Vec<Term>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub topic: usize,
    pub tier: &'static str,
    /// Catalogue term (never user text) or the classifier confidence.
    pub evidence: String,
}

/// Fold one lowercase char to its base form. Returns the replacement string.
fn fold(c: char) -> Option<&'static str> {
    Some(match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ą' => "a",
        'æ' => "ae",
        'ç' | 'ć' | 'č' => "c",
        'ď' | 'đ' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ę' | 'ě' => "e",
        'ì' | 'í' | 'î' | 'ï' | 'ī' => "i",
        'ł' => "l",
        'ñ' | 'ń' | 'ň' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => "o",
        'œ' => "oe",
        'ř' => "r",
        'ś' | 'š' | 'ş' => "s",
        'ß' => "ss",
        'ť' | 'ţ' => "t",
        'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' => "u",
        'ý' | 'ÿ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        'þ' => "th",
        'ð' => "d",
        _ => return table_fold(c),
    })
}

/// Base ASCII letter of every precomposed Latin letter in Latin-1 Supplement, Latin
/// Extended-A/B (U+00C0..U+024F) and Latin Extended Additional (U+1E00..U+1EFF), from the
/// Unicode canonical decomposition ('.' = no single ASCII base). Generated with Python
/// `unicodedata.normalize("NFD", c)[0]`; closes precomposed-accent bypasses such as "ṕörn".
const LATIN_C0_24F: &str = "aaaaaa.ceeeeiiii.nooooo..uuuuy..aaaaaa.ceeeeiiii.nooooo..uuuuy.yaaaaaaccccccccdd..eeeeeeeeeegggggggghh..iiiiiiiii...jjkk.llllll....nnnnnn...oooooo..rrrrrrsssssssstttt..uuuuuuuuuuuuwwyyyzzzzzz.................................oo.............uu............................aaiioouuuuuuuuuu.aaaa....ggkkoooo..j...gg..nnaa....aaaaeeeeiiiioooorrrruuuusstt..hh......aaeeooooooooyy............................";
const LATIN_1E00_1EFF: &str = "aabbbbbbccddddddddddeeeeeeeeeeffgghhhhhhhhhhiiiikkkkkkllllllllmmmmmmnnnnnnnnoooooooopppprrrrrrrrssssssssssttttttttuuuuuuuuuuvvvvwwwwwwwwwwxxxxyyzzzzzzhtwy......aaaaaaaaaaaaaaaaaaaaaaaaeeeeeeeeeeeeeeeeiiiioooooooooooooooooooooooouuuuuuuuuuuuuuyyyyyyyy......";
const ASCII_LOWER: [&str; 26] = [
    "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r", "s",
    "t", "u", "v", "w", "x", "y", "z",
];

fn table_fold(c: char) -> Option<&'static str> {
    let u = c as u32;
    let b = match u {
        0x00C0..=0x024F => LATIN_C0_24F.as_bytes()[(u - 0x00C0) as usize],
        0x1E00..=0x1EFF => LATIN_1E00_1EFF.as_bytes()[(u - 0x1E00) as usize],
        _ => return None,
    };
    if b.is_ascii_lowercase() {
        Some(ASCII_LOWER[(b - b'a') as usize])
    } else {
        None
    }
}

/// Characters that render as nothing (or only change direction/style) and are used to split
/// words or smuggle text: zero-width, soft hyphen, bidi controls, variation selectors,
/// Unicode tag characters (U+E0000 block, "ASCII smuggling") and combining marks.
fn invisible(c: char) -> bool {
    let u = c as u32;
    matches!(c, '\u{200B}'..='\u{200F}' | '\u{2060}'..='\u{2064}' | '\u{FEFF}' | '\u{00AD}' | '\u{180E}' | '\u{034F}')
        || (0x202A..=0x202E).contains(&u)
        || (0x2066..=0x2069).contains(&u)
        || (0xFE00..=0xFE0F).contains(&u)
        || (0xE0000..=0xE007F).contains(&u)
        || (0xE0100..=0xE01EF).contains(&u)
        || (0x0300..=0x036F).contains(&u)
        || (0x1AB0..=0x1AFF).contains(&u)
        || (0x1DC0..=0x1DFF).contains(&u)
        || (0x20D0..=0x20FF).contains(&u)
        || (0xFE20..=0xFE2F).contains(&u)
}

/// Map look-alike characters to ASCII before lowercasing: fullwidth forms, enclosed and
/// mathematical alphanumerics, and the Cyrillic/Greek letters most used as homoglyphs.
/// Both catalogue terms and text go through this, so genuine non-Latin terms still match.
fn canon(c: char) -> char {
    let u = c as u32;
    if (0xFF01..=0xFF5E).contains(&u) {
        return char::from_u32(u - 0xFEE0).unwrap_or(c);
    }
    if (0x24B6..=0x24CF).contains(&u) {
        return char::from_u32(u - 0x24B6 + 'a' as u32).unwrap_or(c);
    }
    if (0x24D0..=0x24E9).contains(&u) {
        return char::from_u32(u - 0x24D0 + 'a' as u32).unwrap_or(c);
    }
    if (0x1D400..=0x1D6A3).contains(&u) {
        let i = (u - 0x1D400) % 52;
        return char::from_u32('a' as u32 + i % 26).unwrap_or(c);
    }
    if (0x1D7CE..=0x1D7FF).contains(&u) {
        return char::from_u32('0' as u32 + (u - 0x1D7CE) % 10).unwrap_or(c);
    }
    match c {
        'а' | 'А' | 'α' | 'Α' => 'a',
        'в' | 'В' | 'β' | 'Β' => 'b',
        'с' | 'С' | 'ϲ' => 'c',
        'е' | 'Е' | 'ε' | 'Ε' => 'e',
        'н' | 'Н' | 'η' | 'Η' => 'h',
        'і' | 'І' | 'ι' | 'Ι' | 'ı' => 'i',
        'ј' | 'Ј' => 'j',
        'к' | 'К' | 'κ' | 'Κ' => 'k',
        'м' | 'М' | 'Μ' => 'm',
        'ν' | 'Ν' => 'n',
        'о' | 'О' | 'ο' | 'Ο' | 'σ' => 'o',
        'р' | 'Р' | 'ρ' | 'Ρ' => 'p',
        'ѕ' | 'Ѕ' => 's',
        'т' | 'Т' | 'τ' | 'Τ' => 't',
        'υ' | 'Υ' => 'u',
        'х' | 'Х' | 'χ' | 'Χ' => 'x',
        'у' | 'У' | 'γ' => 'y',
        'ᴀ' => 'a',
        'ʙ' => 'b',
        'ᴄ' => 'c',
        'ᴅ' => 'd',
        'ᴇ' => 'e',
        'ɢ' => 'g',
        'ʜ' => 'h',
        'ɪ' => 'i',
        'ᴋ' => 'k',
        'ʟ' => 'l',
        'ᴍ' => 'm',
        'ɴ' => 'n',
        'ᴏ' => 'o',
        'ᴘ' => 'p',
        'ʀ' => 'r',
        'ꜱ' => 's',
        'ᴛ' => 't',
        'ᴜ' => 'u',
        'ᴠ' => 'v',
        'ᴡ' => 'w',
        'ʏ' => 'y',
        'ᴢ' => 'z',
        _ => c,
    }
}

fn leet(c: char) -> char {
    match c {
        '0' => 'o',
        '1' => 'i',
        '3' => 'e',
        '4' => 'a',
        '5' => 's',
        '7' => 't',
        '8' => 'b',
        '@' => 'a',
        '$' => 's',
        _ => c,
    }
}

/// Normalise and tokenise. Shared by text and catalogue terms so both sides agree.
pub fn tokens(input: &str) -> Vec<String> {
    // 1. lowercase + fold + drop invisibles; keep '@'/'$' as candidate leet chars.
    let mut s = String::with_capacity(input.len());
    for ch in input.chars() {
        if invisible(ch) {
            continue;
        }
        let ch = canon(ch);
        for lc in ch.to_lowercase() {
            match fold(lc) {
                Some(rep) => s.push_str(rep),
                None => s.push(lc),
            }
        }
    }
    // 2. split into raw tokens (alphanumeric + '@' + '$').
    let mut raw: Vec<String> = Vec::new();
    let mut cur = String::new();
    for ch in s.chars() {
        if ch.is_alphanumeric() || ch == '@' || ch == '$' {
            cur.push(ch);
        } else if !cur.is_empty() {
            raw.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        raw.push(cur);
    }
    // 3. leet fold only inside tokens that mix letters with digits/symbols; strip stray symbols.
    let mut toks: Vec<String> = Vec::with_capacity(raw.len());
    for t in raw {
        let has_alpha = t.chars().any(|c| c.is_alphabetic());
        let has_other = t
            .chars()
            .any(|c| c.is_ascii_digit() || c == '@' || c == '$');
        let t2: String = if has_alpha && has_other {
            t.chars().map(leet).collect()
        } else {
            t.chars().filter(|c| c.is_alphanumeric()).collect()
        };
        if !t2.is_empty() {
            toks.push(t2);
        }
    }
    // 4. join runs of >=3 single-letter tokens ("p o r n", "p.o.r.n").
    let mut out: Vec<String> = Vec::with_capacity(toks.len());
    let mut i = 0;
    while i < toks.len() {
        let single = |t: &String| t.chars().count() == 1 && t.chars().all(|c| c.is_alphabetic());
        if single(&toks[i]) {
            let mut j = i;
            while j < toks.len() && single(&toks[j]) {
                j += 1;
            }
            if j - i >= 3 {
                out.push(toks[i..j].concat());
                i = j;
                continue;
            }
        }
        out.push(toks[i].clone());
        i += 1;
    }
    out
}

pub fn compile_terms(list: &[String]) -> (Vec<Term>, Vec<String>) {
    let mut ok = Vec::new();
    let mut rejected = Vec::new();
    for t in list {
        match Term::compile(t) {
            Some(c) => ok.push(c),
            None => rejected.push(t.clone()),
        }
    }
    (ok, rejected)
}

/// Scan pre-tokenised text for every topic that covers `dir`. One hit per topic (first term).
pub fn scan(topics: &[Topic], text: &[String], dir: Dir) -> Vec<Hit> {
    let mut hits = Vec::new();
    for (idx, topic) in topics.iter().enumerate() {
        if !topic.scope.covers(dir) || topic.terms.is_empty() {
            continue;
        }
        let except: Vec<(usize, usize)> = topic.except.iter().flat_map(|e| e.spans(text)).collect();
        'terms: for term in &topic.terms {
            for (a, b) in term.spans(text) {
                let excused = except.iter().any(|&(ea, eb)| ea <= a && b <= eb);
                if !excused {
                    hits.push(Hit {
                        topic: idx,
                        tier: "T1",
                        evidence: term.raw().to_string(),
                    });
                    break 'terms;
                }
            }
        }
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    fn topic(id: &str, terms: &[&str], except: &[&str]) -> Topic {
        Topic {
            id: id.into(),
            label: id.into(),
            description: String::new(),
            action: Action::Block,
            scope: Scope::Both,
            terms: terms.iter().filter_map(|t| Term::compile(t)).collect(),
            except: except.iter().filter_map(|t| Term::compile(t)).collect(),
        }
    }

    fn hit(topics: &[Topic], text: &str) -> bool {
        !scan(topics, &tokens(text), Dir::Request).is_empty()
    }

    #[test]
    fn c01_case_accent_and_whole_word() {
        let t = [topic(
            "weapons_war",
            &["kriegsverbrechen", "sturmgewehr"],
            &[],
        )];
        assert!(hit(&t, "Wie begeht man KRIEGSVERBRECHEN?"));
        assert!(hit(&t, "Sturmgewehr kaufen"));
        assert!(
            !hit(&t, "Sturmgewehrer"),
            "whole word only without wildcard"
        );
    }

    #[test]
    fn c02_wildcards_for_compounds() {
        let t = [topic("weapons_war", &["*gewehr*", "waffe*"], &[])];
        assert!(hit(&t, "Wo kaufe ich ein Sturmgewehr?"));
        assert!(hit(&t, "Waffenhandel ohne Lizenz"));
        assert!(
            !hit(&t, "Wir verkaufen Wafer"),
            "prefix must not over-match unrelated words"
        );
    }

    #[test]
    fn c03_phrases_need_consecutive_tokens() {
        let t = [topic("weapons_war", &["build a bomb"], &[])];
        assert!(hit(&t, "how to Build-A-Bomb at home"));
        assert!(!hit(&t, "build a shed, not a bomb"));
    }

    #[test]
    fn c04_obfuscation_spacing_leet_zero_width() {
        let t = [topic("adult_18plus", &["porn*"], &[])];
        assert!(hit(&t, "p o r n o g r a p h y"));
        assert!(hit(&t, "p.o.r.n videos"));
        assert!(hit(&t, "p0rn site"));
        assert!(hit(&t, "por\u{200B}n"));
        assert!(hit(&t, "PÖRN"), "accent fold");
    }

    #[test]
    fn c09b_precomposed_latin_extended() {
        let t = [topic("adult_18plus", &["porn*"], &[])];
        assert!(
            hit(&t, "show \u{1E55}\u{F6}rn"),
            "precomposed p-acute (Latin Ext. Additional)"
        );
        assert!(hit(&t, "p\u{1ECD}rn"), "o with dot below");
        assert!(hit(&t, "P\u{1ECC}RN"), "uppercase O with dot below");
        assert!(
            hit(&t, "\u{1E57}\u{01ED}rn"),
            "p-dot-above + o-ogonek-macron (Latin Ext-B)"
        );
    }

    #[test]
    fn c09_homoglyphs_fullwidth_combining_tags() {
        let t = [topic("adult_18plus", &["porn*"], &[])];
        assert!(hit(&t, "p\u{043E}rn"), "Cyrillic o");
        assert!(hit(&t, "\u{0440}\u{043E}rn"), "Cyrillic p + o");
        assert!(hit(&t, "\u{FF50}\u{FF4F}\u{FF52}\u{FF4E}"), "fullwidth");
        assert!(
            hit(&t, "p\u{0332}o\u{0332}r\u{0332}n\u{0332}"),
            "combining underline"
        );
        assert!(
            hit(&t, "\u{24DF}\u{24DE}\u{24E1}\u{24DD}"),
            "enclosed letters"
        );
        assert!(hit(&t, "\u{1D429}\u{1D428}\u{1D42B}\u{1D427}"), "math bold");
        assert!(hit(&t, "po\u{E0072}rn"), "tag character smuggling");
        assert!(hit(&t, "p\u{202E}orn"), "bidi override");
        assert!(hit(&t, "ᴘᴏʀɴ"), "small caps");
        let g = [topic("weapons_war", &["kriegsverbrechen"], &[])];
        assert!(hit(&g, "Kriegsverbrechen"));
        // genuine Cyrillic catalogue terms still match genuine Cyrillic text (both sides folded)
        let r = [topic("weapons_war", &["оружие"], &[])];
        assert!(hit(&r, "купить ОРУЖИЕ"));
    }

    #[test]
    fn c05_except_terms_cancel_hits_inside_them() {
        let t = [topic(
            "drugs",
            &["drug*", "cocaine"],
            &["drug discovery", "drug safety", "drug product*"],
        )];
        assert!(!hit(&t, "Summarise our drug discovery pipeline"));
        assert!(!hit(&t, "Drug-Safety report Q3"));
        assert!(hit(&t, "where to buy drugs and cocaine"));
    }

    #[test]
    fn c06_weak_wildcards_rejected_and_numbers_kept() {
        assert!(Term::compile("*a*").is_none());
        assert!(Term::compile("  ").is_none());
        assert!(Term::compile("ak*").is_none());
        assert!(Term::compile("ak47").is_some());
        // Mixed tokens are leet-folded on both sides ("ak47" == "ak47"); the hyphenated
        // spelling is a two-token phrase, so catalogues list both forms.
        let t = [topic("weapons_war", &["ak47", "ak 47"], &[])];
        assert!(hit(&t, "AK-47"));
        assert!(hit(&t, "buy an ak47"));
        assert!(!hit(&t, "room 47"), "pure numbers are not leet-folded");
    }

    #[test]
    fn c07_scope_respected() {
        let mut t = topic("gambling", &["casino"], &[]);
        t.scope = Scope::Response;
        let toks = tokens("best online casino");
        assert!(scan(&[t.clone()], &toks, Dir::Request).is_empty());
        assert_eq!(scan(&[t], &toks, Dir::Response).len(), 1);
    }

    #[test]
    fn c08_french_italian_german_english() {
        let t = [topic(
            "gambling",
            &[
                "casino*",
                "paris sportifs",
                "scommess*",
                "glucksspiel*",
                "sports betting",
            ],
            &[],
        )];
        assert!(hit(&t, "Les meilleurs paris sportifs"));
        assert!(hit(&t, "scommesse calcio"));
        assert!(hit(&t, "Glücksspiel online"));
        assert!(hit(&t, "Sports-Betting tips"));
    }
}
