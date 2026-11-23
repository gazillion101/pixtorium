//! AS-130: a request for a change put politely ("could you straighten the
//! horizon?", "is it possible to make it warmer?"), told from a question
//! about how to use Pixtorium ("how do I straighten the horizon?"), in the
//! nine languages the assistant answers in.

/// The marks of a polite request, lower case.
const POLITE: &[&str] = &[
    // English
    "could you",
    "can you",
    "would you",
    "will you",
    "is it possible",
    "would it be possible",
    "would you mind",
    "please",
    // Spanish
    "podrías",
    "podria",
    "podría",
    "puedes",
    "puede usted",
    "sería posible",
    "seria posible",
    "es posible",
    "por favor",
    // French
    "pourriez-vous",
    "pourrais-tu",
    "peux-tu",
    "pouvez-vous",
    "est-il possible",
    "serait-il possible",
    "s'il vous plaît",
    "s'il vous plait",
    "s'il te plaît",
    "s’il vous plaît",
    "s’il te plaît",
    // German
    "könnten sie",
    "könntest du",
    "kannst du",
    "können sie",
    "wäre es möglich",
    "ist es möglich",
    "bitte",
    // Italian
    "potrebbe",
    "potresti",
    "puoi ",
    "può ",
    "sarebbe possibile",
    "è possibile",
    "per favore",
    // Russian
    "можно ли",
    "можно",
    "могли бы",
    "можете",
    "сможете",
    "получится ли",
    "пожалуйста",
    "было бы возможно",
    "не могли бы",
    // Arabic
    "هل يمكنك",
    "هل يمكنكم",
    "هل بإمكانك",
    "هل بإمكانكم",
    "هل يمكن",
    "من فضلك",
    "لو سمحت",
    // Chinese
    "能不能",
    "能否",
    "可以",
    "请",
    "麻烦",
    "帮忙",
    "帮我",
    // Japanese
    "ていただけ",
    "てもらえ",
    "てくれ",
    "ください",
    "お願い",
    "できますか",
    "もしよろしければ",
];

/// The marks of a question about how to use the editor: how, where, what a
/// thing does.
const HOW: &[&str] = &[
    "how ",
    "how?",
    "where ",
    "what does",
    "which menu",
    "what is the shortcut",
    "cómo",
    "dónde",
    "qué hace",
    "comment ",
    "où ",
    "que fait",
    "wie ",
    "wo ",
    "was macht",
    "come ",
    "dove ",
    "cosa fa",
    "как ",
    "где ",
    "что делает",
    "كيف",
    "أين",
    "ماذا يفعل",
    "怎么",
    "如何",
    "在哪",
    "哪里",
    "どうやって",
    "使い方",
    "何を",
    "что можно",
    "什么",
    "技巧",
    "what can",
    "any tips",
    "tell me",
    "explain",
    "whether",
    "is my ",
    "do you think",
    "should i",
    "recommend",
    "suggest",
    "dime ",
    "dime,",
    "explica ",
    "explícame",
    " si mi ",
    "dis-moi",
    "explique",
    "sag mir",
    "erklär",
    "ob mein",
    "dimmi ",
    "dimmi,",
    "spiega ",
    "spiegami",
    "скажи мне",
    "скажите мне",
    "объясни",
    "посоветуй",
    "أخبرني",
    "اشرح",
    "告诉我",
    "解释",
    "教えて",
    "どうすれば",
    "どこ",
    "方法",
];

/// The person's words: the lines in brackets (the editor's notes) left out.
fn words(text: &str) -> String {
    text.lines()
        .filter(|l| !l.trim_start().starts_with('['))
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Whether `text` asks how to use the editor (how, where, what a thing does).
pub fn asks_how(text: &str) -> bool {
    let w = format!("{} ", words(text));
    HOW.iter().any(|h| w.contains(h))
}

/// Whether `text` is a request for a change put politely: a polite form,
/// and not a question about how to do it.
pub fn is_polite_request(text: &str) -> bool {
    let w = format!("{} ", words(text));
    POLITE.iter().any(|p| w.contains(p)) && !asks_how(text)
}

/// AS-130: what the help reply adds when the request it was called for
/// asks for the change.
pub const DO_IT: &str = "\nThe person asked you to make this change (a polite request, not a question about how to use Pixtorium): make it now with the operation above, then say what you did. Do not only tell them where it is.";

#[cfg(test)]
mod tests {
    use super::*;

    /// AS-130: the polite requests the tuned model looked up instead of
    /// making (the held-out requests, 2026-11-22), and questions about how.
    #[test]
    fn a_polite_request_is_told_from_a_how_to_question() {
        for t in [
            "Could you please straighten the horizon?",
            "Is it possible to make it warmer?",
            "Potrebbe per favore rettificare la linea dell'orizzonte?",
            "¿sería posible uniformar la piel de la persona, por favor?",
            "wäre es möglich, mehr Ausdruck zu geben und die lokalen Details zu betonen?",
            "Подскажите, можно ли сделать лицо немного светлее? Заранее спасибо.",
            "Здравствуйте, было бы возможно превратить этот снимок в стиль акварельной живописи?",
            "هل بإمكانك تعديل ميل خط الأفق من فضلك؟",
            "请问能否帮忙校正一下地平线？",
            "赤い目の部分、もしよろしければ修正していただけませんか？",
            "Bonjour, pourriez-vous corriger l'effet yeux rouges sur cette photo ?",
        ] {
            assert!(is_polite_request(t), "{t}");
        }
        for t in [
            "How do I straighten the horizon?",
            "Where is the red eye removal?",
            "¿Cómo puedo unir varias fotos en una panorámica?",
            "Comment puis-je utiliser Couleur fluctuante ?",
            "Подскажите, как убрать красные глаза?",
            "كيف أمسح الأدلة الإرشادية؟",
            "如何使用“剪切”删除图像的一部分？",
            "描いたパスに沿ってぼかすには、パスぼかしをどう使えばいいですか？",
            "make it warmer",
            "Could you tell me whether my photo is sharp enough to print?",
            "Könnten Sie mir erklären, was Klarheit macht?",
            "Is my photo sharp enough to print?",
            "グラデーションツールの使い方を教えてください。",
            "Фото выглядит плоским и тусклым — что можно сделать, чтобы оно стало выразительнее?",
            "有什么技巧可以去掉开闪光灯拍照时的红眼？",
        ] {
            assert!(!is_polite_request(t), "{t}");
        }
    }

    #[test]
    fn the_editors_notes_are_not_the_persons_words() {
        assert!(!is_polite_request(
            "make it warmer\n[State of \"a\": please note nothing]"
        ));
    }
}
