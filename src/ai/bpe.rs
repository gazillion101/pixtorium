//! A byte-level BPE tokenizer (GPT-2's and BART's), read from a Hugging
//! Face `tokenizer.json`: enough for Florence-2's prompts and answers
//! (OM-2). Text is split as GPT-2 splits it, each piece's bytes are
//! mapped to printable characters and merged pair by pair in the merges'
//! order; added tokens (`<loc_123>` and the like) are whole tokens.

use std::collections::HashMap;

pub struct Bpe {
    vocab: HashMap<String, u32>,
    ranks: HashMap<(String, String), usize>,
    /// Every token by its id, vocabulary and added ones.
    tokens: HashMap<u32, String>,
    /// Added tokens, by their text.
    added: HashMap<String, u32>,
    byte_char: [char; 256],
    char_byte: HashMap<char, u8>,
}

/// GPT-2's map of bytes to printable characters.
fn byte_chars() -> [char; 256] {
    let mut printable: Vec<u32> = (b'!' as u32..=b'~' as u32)
        .chain(0xA1..=0xAC)
        .chain(0xAE..=0xFF)
        .collect();
    let mut chars: Vec<u32> = printable.clone();
    let mut n = 0;
    for b in 0..256u32 {
        if !printable.contains(&b) {
            printable.push(b);
            chars.push(256 + n);
            n += 1;
        }
    }
    let mut out = ['\0'; 256];
    for (b, c) in printable.iter().zip(&chars) {
        out[*b as usize] = char::from_u32(*c).unwrap();
    }
    out
}

/// GPT-2's split: 's 't 're 've 'm 'll 'd, then runs of letters, of
/// digits or of other characters, each with the space before it, and runs
/// of spaces.
fn pieces(text: &str) -> Vec<String> {
    #[derive(PartialEq, Clone, Copy)]
    enum K {
        Letter,
        Digit,
        Other,
        Space,
    }
    let kind = |c: char| {
        if c.is_whitespace() {
            K::Space
        } else if c.is_alphabetic() {
            K::Letter
        } else if c.is_numeric() {
            K::Digit
        } else {
            K::Other
        }
    };
    let cs: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < cs.len() {
        // Contractions.
        if cs[i] == '\'' {
            let rest: String = cs[i + 1..]
                .iter()
                .take(2)
                .collect::<String>()
                .to_lowercase();
            if let Some(s) = ["re", "ve", "ll"].iter().find(|s| rest.starts_with(**s)) {
                out.push(cs[i..i + 1 + s.len()].iter().collect());
                i += 1 + s.len();
                continue;
            }
            if let Some(c) = cs.get(i + 1)
                && matches!(c.to_ascii_lowercase(), 's' | 't' | 'm' | 'd')
            {
                out.push(cs[i..i + 2].iter().collect());
                i += 2;
                continue;
            }
        }
        let start = i;
        // A space joins the run after it, unless more spaces follow.
        let lead = cs[i] == ' ' && cs.get(i + 1).is_some_and(|c| kind(*c) != K::Space);
        if lead {
            i += 1;
        }
        let k = kind(cs[i]);
        if k == K::Space {
            // Runs of spaces, leaving the last for the word after it.
            let mut j = i;
            while j < cs.len() && kind(cs[j]) == K::Space {
                j += 1;
            }
            if j < cs.len() && j - i > 1 {
                j -= 1;
            }
            out.push(cs[start..j].iter().collect());
            i = j;
            continue;
        }
        while i < cs.len() && kind(cs[i]) == k {
            i += 1;
        }
        out.push(cs[start..i].iter().collect());
    }
    out
}

impl Bpe {
    /// Reads a `tokenizer.json` (a BPE model).
    pub fn from_json(text: &str) -> Result<Bpe, String> {
        let v: serde_json::Value =
            serde_json::from_str(text).map_err(|e| format!("tokenizer: {e}"))?;
        let model = &v["model"];
        let vocab: HashMap<String, u32> = model["vocab"]
            .as_object()
            .ok_or("tokenizer: no vocabulary")?
            .iter()
            .filter_map(|(k, id)| Some((k.clone(), id.as_u64()? as u32)))
            .collect();
        let mut ranks = HashMap::new();
        for (r, m) in model["merges"]
            .as_array()
            .ok_or("tokenizer: no merges")?
            .iter()
            .enumerate()
        {
            let pair = match m {
                serde_json::Value::String(s) => s
                    .split_once(' ')
                    .map(|(a, b)| (a.to_string(), b.to_string())),
                serde_json::Value::Array(a) if a.len() == 2 => Some((
                    a[0].as_str().unwrap_or("").into(),
                    a[1].as_str().unwrap_or("").into(),
                )),
                _ => None,
            };
            if let Some(p) = pair {
                ranks.insert(p, r);
            }
        }
        let mut tokens: HashMap<u32, String> =
            vocab.iter().map(|(k, id)| (*id, k.clone())).collect();
        let mut added = HashMap::new();
        for t in v["added_tokens"].as_array().into_iter().flatten() {
            if let (Some(id), Some(s)) = (t["id"].as_u64(), t["content"].as_str()) {
                tokens.insert(id as u32, s.to_string());
                added.insert(s.to_string(), id as u32);
            }
        }
        let byte_char = byte_chars();
        let char_byte = byte_char
            .iter()
            .enumerate()
            .map(|(b, c)| (*c, b as u8))
            .collect();
        Ok(Bpe {
            vocab,
            ranks,
            tokens,
            added,
            byte_char,
            char_byte,
        })
    }

    fn merge(&self, piece: &str) -> Vec<u32> {
        let mut parts: Vec<String> = piece
            .bytes()
            .map(|b| self.byte_char[b as usize].to_string())
            .collect();
        loop {
            let best = (0..parts.len().saturating_sub(1))
                .filter_map(|i| {
                    self.ranks
                        .get(&(parts[i].clone(), parts[i + 1].clone()))
                        .map(|r| (*r, i))
                })
                .min();
            let Some((_, i)) = best else { break };
            let joined = format!("{}{}", parts[i], parts[i + 1]);
            parts.splice(i..i + 2, [joined]);
        }
        parts
            .iter()
            .map(|p| self.vocab.get(p).copied().unwrap_or(3))
            .collect()
    }

    /// `text` as ids, between `<s>` and `</s>`; added tokens written in it
    /// (`<loc_5>`) are whole tokens.
    pub fn encode(&self, text: &str) -> Vec<u32> {
        let mut ids = vec![self.added.get("<s>").copied().unwrap_or(0)];
        let mut plain = String::new();
        let mut rest = text;
        while let Some(c) = rest.chars().next() {
            let whole = (c == '<')
                .then(|| {
                    rest.find('>')
                        .and_then(|e| self.added.get(&rest[..=e]).map(|id| (*id, e + 1)))
                })
                .flatten();
            if let Some((id, n)) = whole {
                for p in pieces(&plain) {
                    ids.extend(self.merge(&p));
                }
                plain.clear();
                ids.push(id);
                rest = &rest[n..];
            } else {
                plain.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
        for p in pieces(&plain) {
            ids.extend(self.merge(&p));
        }
        ids.push(self.added.get("</s>").copied().unwrap_or(2));
        ids
    }

    /// `ids` as text; added tokens (`<loc_5>`) as they are written.
    pub fn decode(&self, ids: &[u32]) -> String {
        let mut out = String::new();
        let mut bytes: Vec<u8> = Vec::new();
        for id in ids {
            let Some(t) = self.tokens.get(id) else {
                continue;
            };
            if self.added.contains_key(t) {
                out.push_str(&String::from_utf8_lossy(&bytes));
                bytes.clear();
                out.push_str(t);
            } else {
                bytes.extend(t.chars().filter_map(|c| self.char_byte.get(&c)));
            }
        }
        out.push_str(&String::from_utf8_lossy(&bytes));
        out
    }

    pub fn id(&self, token: &str) -> Option<u32> {
        self.added
            .get(token)
            .or_else(|| self.vocab.get(token))
            .copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny vocabulary: "Ġa" and "ab" by merges, two added tokens.
    fn tiny() -> Bpe {
        let json = serde_json::json!({
            "model": {
                "type": "BPE",
                "vocab": {"a": 4, "b": 5, "Ġ": 6, "Ġa": 7, "ab": 8, "Ġab": 9, "c": 10},
                "merges": ["Ġ a", "a b", "Ġa b"]
            },
            "added_tokens": [
                {"id": 0, "content": "<s>"}, {"id": 2, "content": "</s>"},
                {"id": 3, "content": "<unk>"}, {"id": 50, "content": "<loc_7>"}
            ]
        });
        Bpe::from_json(&json.to_string()).unwrap()
    }

    #[test]
    fn merges_in_order_and_wraps_in_s() {
        let t = tiny();
        // "ab ab": "ab" (a b), then " ab" (Ġ a first, then Ġa b).
        assert_eq!(t.encode("ab ab"), vec![0, 8, 9, 2]);
        assert_eq!(t.encode("c"), vec![0, 10, 2]);
    }

    #[test]
    fn decodes_bytes_and_added_tokens() {
        let t = tiny();
        assert_eq!(t.decode(&[0, 8, 9, 50, 2]), "<s>ab ab<loc_7></s>");
    }

    #[test]
    fn splits_as_gpt2_does() {
        assert_eq!(
            pieces("Locate the phrases: it's 2 cars!"),
            vec![
                "Locate", " the", " phrases", ":", " it", "'s", " 2", " cars", "!"
            ]
        );
        assert_eq!(pieces("a  b"), vec!["a", " ", " b"]);
    }

    #[test]
    fn byte_map_is_gpt2s() {
        let m = byte_chars();
        assert_eq!(m[b' ' as usize], 'Ġ');
        assert_eq!(m[b'a' as usize], 'a');
        assert_eq!(m[b'\n' as usize], 'Ċ');
    }
}
