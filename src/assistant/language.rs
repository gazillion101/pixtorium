//! The language a request is written in (AS-126), told from its own words:
//! the script first, then, in Latin script, the common short words and the
//! accents of each language. None when it cannot be told.

use crate::i18n::Lang;

/// Short words each Latin-script language uses all the time, and seldom
/// the others.
const WORDS: [(Lang, &[&str]); 5] = [
    (
        Lang::En,
        &[
            "the", "how", "do", "i", "is", "what", "where", "my", "to", "and", "of", "can", "you",
            "it", "this", "with", "use", "does", "make", "photo", "picture", "image", "please",
            "more", "want",
        ],
    ),
    (
        Lang::Es,
        &[
            "el", "la", "los", "las", "cómo", "como", "qué", "que", "dónde", "mi", "una", "un",
            "para", "con", "es", "puedo", "hago", "foto", "imagen", "del", "en", "y", "uso",
            "esta", "este", "más", "quiero", "hazla", "quita", "ponle",
        ],
    ),
    (
        Lang::Fr,
        &[
            "le", "la", "les", "comment", "où", "je", "mon", "ma", "mes", "une", "un", "pour",
            "avec", "est", "puis", "faire", "photo", "image", "des", "du", "et", "sur", "ce", "ça",
            "pas", "cette", "veux", "moi", "plus", "j", "y", "fais", "rends",
        ],
    ),
    (
        Lang::De,
        &[
            "der", "die", "das", "wie", "wo", "ich", "mein", "meine", "ein", "eine", "für", "mit",
            "ist", "kann", "mache", "foto", "bild", "und", "auf", "den", "dem", "nicht", "du",
            "es", "mal", "zu", "mach", "diesen", "diese", "kannst", "bitte", "etwas", "mehr",
        ],
    ),
    (
        Lang::It,
        &[
            "il", "lo", "la", "gli", "le", "come", "dove", "mio", "mia", "una", "un", "per", "con",
            "è", "posso", "faccio", "foto", "immagine", "del", "della", "e", "che", "uso", "fai",
            "i", "rendi", "questa", "questo", "più", "vorrei", "mi", "togli",
        ],
    ),
];

/// Letters only one of the Latin-script languages writes.
const LETTERS: [(Lang, &str); 4] = [
    (Lang::Es, "ñ¿¡áíóú"),
    (Lang::Fr, "çêâîôûëœàè"),
    (Lang::De, "äöüß"),
    (Lang::It, "ìòù"),
];

/// The language `text` is written in, or None when it cannot be told.
/// Lines in brackets (the editor's notes on the picture's state) are left
/// out.
pub fn of(text: &str) -> Option<Lang> {
    let said: String = text
        .lines()
        .filter(|l| !l.trim_start().starts_with('['))
        .collect::<Vec<_>>()
        .join(" ");
    let (mut arabic, mut cyrillic, mut kana, mut han, mut latin) = (0, 0, 0, 0, 0);
    for c in said.chars() {
        match c as u32 {
            0x0600..=0x06FF | 0x0750..=0x077F | 0xFB50..=0xFEFF => arabic += 1,
            0x0400..=0x04FF => cyrillic += 1,
            0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9F => kana += 1,
            0x4E00..=0x9FFF | 0x3400..=0x4DBF => han += 1,
            _ if c.is_alphabetic() => latin += 1,
            _ => {}
        }
    }
    let other = arabic.max(cyrillic).max(kana + han);
    if other > 0 && other * 2 >= latin {
        return Some(if arabic == other {
            Lang::Ar
        } else if cyrillic == other {
            Lang::Ru
        } else if kana > 0 {
            Lang::Ja
        } else {
            Lang::ZhHans
        });
    }
    if latin == 0 {
        return None;
    }
    let lower = said.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphabetic())
        .filter(|w| !w.is_empty())
        .collect();
    let mut best: Option<(Lang, usize)> = None;
    let mut second = 0;
    for (lang, common) in WORDS {
        let mut score = words.iter().filter(|w| common.contains(w)).count() * 2;
        if let Some((_, letters)) = LETTERS.iter().find(|(l, _)| *l == lang) {
            score += lower
                .chars()
                .filter(|c| letters.contains(*c))
                .count()
                .min(3);
        }
        match best {
            Some((_, b)) if score <= b => second = second.max(score),
            _ => {
                second = best.map_or(0, |(_, b)| b);
                best = Some((lang, score));
            }
        }
    }
    best.filter(|&(_, b)| b >= 2 && b > second).map(|(l, _)| l)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AS-126: the requests' languages, from the held-out questions.
    #[test]
    fn a_request_is_told_by_its_words() {
        for (text, lang) in [
            ("How do I use New to start a blank image?", Lang::En),
            (
                "¿Cómo uso la función Piel para suavizar la piel en una foto?",
                Lang::Es,
            ),
            (
                "Как использовать функцию «Цвет» для настройки цветов на фото?",
                Lang::Ru,
            ),
            (
                "Comment dissocier des calques ou des objets après les avoir groupés ?",
                Lang::Fr,
            ),
            ("Wie kann ich die Hilfslinien löschen?", Lang::De),
            ("Come posso usare la sfocatura del vento?", Lang::It),
            ("كيف أمسح الأدلة الإرشادية؟", Lang::Ar),
            (
                "描いたパスに沿ってぼかすには、パスぼかしをどう使えばいいですか？",
                Lang::Ja,
            ),
            ("如何使用“剪切”删除图像的一部分？", Lang::ZhHans),
        ] {
            assert_eq!(of(text), Some(lang), "{text}");
        }
    }

    /// The editor's notes in brackets are not the person's words, and
    /// words of no language tell nothing.
    #[test]
    fn notes_and_bare_names_tell_nothing() {
        assert_eq!(
            of("Wie kann ich das Bild drehen?\n[Open images: the picture is a photo]"),
            Some(Lang::De)
        );
        assert_eq!(of("Curves"), None);
        assert_eq!(of("1234 ?"), None);
    }
}
