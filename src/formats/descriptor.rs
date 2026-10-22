//! Photoshop action descriptors (the "Descriptor structure" of Adobe's file
//! format specification): the nested objects in which Photoshop stores fill
//! layers, layer styles and many adjustments. Read defensively: lengths
//! are checked and nesting is limited, so a damaged file fails cleanly.

/// A value in a descriptor.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Obj(Descriptor),
    List(Vec<Value>),
    Num(f64),
    /// A number with a unit (`#Pxl`, `#Prc`, `#Ang`, …).
    Unit(String, f64),
    Int(i64),
    Bool(bool),
    Text(String),
    /// An enumerated value: its type and the value.
    Enum(String, String),
    Class(String),
    Raw(Vec<u8>),
    /// A reference or object array: kept unparsed.
    Other,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Descriptor {
    pub class: String,
    pub items: Vec<(String, Value)>,
}

impl Descriptor {
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.items.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    /// A number (plain, with a unit, integer or boolean).
    pub fn num(&self, key: &str) -> Option<f64> {
        self.get(key)?.as_num()
    }

    pub fn boolean(&self, key: &str) -> Option<bool> {
        match self.get(key)? {
            Value::Bool(b) => Some(*b),
            v => v.as_num().map(|n| n != 0.0),
        }
    }

    pub fn obj(&self, key: &str) -> Option<&Descriptor> {
        match self.get(key)? {
            Value::Obj(d) => Some(d),
            _ => None,
        }
    }

    pub fn list(&self, key: &str) -> Option<&[Value]> {
        match self.get(key)? {
            Value::List(l) => Some(l),
            _ => None,
        }
    }

    pub fn enumerated(&self, key: &str) -> Option<&str> {
        match self.get(key)? {
            Value::Enum(_, v) => Some(v),
            _ => None,
        }
    }

    pub fn text(&self, key: &str) -> Option<&str> {
        match self.get(key)? {
            Value::Text(t) => Some(t),
            _ => None,
        }
    }

    /// An RGB color object (`RGBC`, 0..255 doubles), or grayscale.
    pub fn color(&self, key: &str) -> Option<[u8; 3]> {
        let c = self.obj(key)?;
        let v = |k: &str| c.num(k).map(|v| v.round().clamp(0.0, 255.0) as u8);
        match (v("Rd  "), v("Grn "), v("Bl  ")) {
            (Some(r), Some(g), Some(b)) => Some([r, g, b]),
            _ => c
                .num("Gry ")
                .map(|g| [(255.0 - g * 2.55).round().clamp(0.0, 255.0) as u8; 3]),
        }
    }
}

impl Value {
    pub fn as_num(&self) -> Option<f64> {
        match self {
            Value::Num(n) | Value::Unit(_, n) => Some(*n),
            Value::Int(i) => Some(*i as f64),
            Value::Bool(b) => Some(*b as u8 as f64),
            _ => None,
        }
    }

    pub fn as_obj(&self) -> Option<&Descriptor> {
        match self {
            Value::Obj(d) => Some(d),
            _ => None,
        }
    }
}

struct R<'a> {
    b: &'a [u8],
    at: usize,
}

const DEPTH: usize = 32;

impl<'a> R<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(n).filter(|&e| e <= self.b.len())?;
        let s = &self.b[self.at..end];
        self.at = end;
        Some(s)
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_be_bytes(self.take(4)?.try_into().ok()?))
    }
    fn f64(&mut self) -> Option<f64> {
        Some(f64::from_be_bytes(self.take(8)?.try_into().ok()?))
    }
    /// A class or key id: a length, or 0 for four characters.
    fn id(&mut self) -> Option<String> {
        let n = self.u32()? as usize;
        let n = if n == 0 { 4 } else { n };
        if n > 1 << 16 {
            return None;
        }
        Some(String::from_utf8_lossy(self.take(n)?).into_owned())
    }
    /// A Unicode string: a count of UTF-16 units, then the units.
    fn unicode(&mut self) -> Option<String> {
        let n = self.u32()? as usize;
        if n > 1 << 20 {
            return None;
        }
        let raw = self.take(n * 2)?;
        let units: Vec<u16> = raw
            .chunks(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        Some(
            String::from_utf16_lossy(&units)
                .trim_end_matches('\0')
                .to_string(),
        )
    }
    fn descriptor(&mut self, depth: usize) -> Option<Descriptor> {
        if depth > DEPTH {
            return None;
        }
        self.unicode()?;
        let class = self.id()?;
        let n = self.u32()? as usize;
        let mut items = Vec::with_capacity(n.min(256));
        for _ in 0..n {
            let key = self.id()?;
            let ty = self.take(4)?;
            items.push((key, self.value(ty, depth)?));
        }
        Some(Descriptor { class, items })
    }
    fn value(&mut self, ty: &[u8], depth: usize) -> Option<Value> {
        Some(match ty {
            b"Objc" | b"GlbO" => Value::Obj(self.descriptor(depth + 1)?),
            b"VlLs" => {
                let n = self.u32()? as usize;
                let mut l = Vec::with_capacity(n.min(1024));
                for _ in 0..n {
                    let t = self.take(4)?;
                    l.push(self.value(t, depth + 1)?);
                }
                Value::List(l)
            }
            b"doub" => Value::Num(self.f64()?),
            b"UntF" => {
                let unit = String::from_utf8_lossy(self.take(4)?).into_owned();
                Value::Unit(unit, self.f64()?)
            }
            b"UnFl" => {
                let unit = String::from_utf8_lossy(self.take(4)?).into_owned();
                let n = self.u32()? as usize;
                let mut l = Vec::with_capacity(n.min(1024));
                for _ in 0..n {
                    l.push(Value::Unit(unit.clone(), self.f64()?));
                }
                Value::List(l)
            }
            b"long" => Value::Int(self.u32()? as i32 as i64),
            b"comp" => Value::Int(i64::from_be_bytes(self.take(8)?.try_into().ok()?)),
            b"bool" => Value::Bool(self.take(1)?[0] != 0),
            b"TEXT" => Value::Text(self.unicode()?),
            b"enum" => {
                let t = self.id()?;
                Value::Enum(t, self.id()?)
            }
            b"type" | b"GlbC" => {
                self.unicode()?;
                Value::Class(self.id()?)
            }
            b"alis" | b"tdta" | b"Pth " => {
                let n = self.u32()? as usize;
                Value::Raw(self.take(n)?.to_vec())
            }
            b"obj " => {
                let n = self.u32()? as usize;
                for _ in 0..n {
                    let t = self.take(4)?;
                    match t {
                        b"prop" => {
                            self.unicode()?;
                            self.id()?;
                            self.id()?;
                        }
                        b"Clss" => {
                            self.unicode()?;
                            self.id()?;
                        }
                        b"Enmr" => {
                            self.unicode()?;
                            self.id()?;
                            self.id()?;
                            self.id()?;
                        }
                        b"rele" => {
                            self.unicode()?;
                            self.id()?;
                            self.u32()?;
                        }
                        b"Idnt" | b"indx" => {
                            self.u32()?;
                        }
                        b"name" => {
                            self.unicode()?;
                            self.id()?;
                            self.unicode()?;
                        }
                        _ => return None,
                    }
                }
                Value::Other
            }
            b"ObAr" => {
                // An object array: a version, then a descriptor-like body
                // whose items are unit-float lists.
                self.u32()?;
                Value::Obj(self.descriptor(depth + 1)?)
            }
            _ => return None,
        })
    }
}

/// A descriptor at the start of `b` (after any version words the caller
/// has skipped).
pub fn read(b: &[u8]) -> Option<Descriptor> {
    R { b, at: 0 }.descriptor(0)
}

/// A descriptor block as layers keep them: a version (16), then the
/// descriptor. Some blocks (layer styles) carry a second version first.
pub fn read_versioned(b: &[u8]) -> Option<Descriptor> {
    for skip in [4, 8] {
        if b.len() >= skip
            && b[skip - 4..skip] == 16u32.to_be_bytes()
            && let Some(d) = read(&b[skip..])
        {
            return Some(d);
        }
    }
    None
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Builds descriptors for tests.
    pub fn id(s: &str) -> Vec<u8> {
        if s.len() == 4 {
            [&[0u8, 0, 0, 0][..], s.as_bytes()].concat()
        } else {
            [&(s.len() as u32).to_be_bytes()[..], s.as_bytes()].concat()
        }
    }

    pub fn desc(class: &str, items: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut v = 1u32.to_be_bytes().to_vec();
        v.extend([0, 0]);
        v.extend(id(class));
        v.extend((items.len() as u32).to_be_bytes());
        for (k, val) in items {
            v.extend(id(k));
            v.extend(val);
        }
        v
    }

    pub fn doub(x: f64) -> Vec<u8> {
        [&b"doub"[..], &x.to_be_bytes()].concat()
    }

    pub fn unit(u: &str, x: f64) -> Vec<u8> {
        [&b"UntF"[..], u.as_bytes(), &x.to_be_bytes()].concat()
    }

    pub fn long(x: i32) -> Vec<u8> {
        [&b"long"[..], &x.to_be_bytes()].concat()
    }

    pub fn boolean(x: bool) -> Vec<u8> {
        vec![b'b', b'o', b'o', b'l', x as u8]
    }

    pub fn enumerated(t: &str, v: &str) -> Vec<u8> {
        [&b"enum"[..], &id(t), &id(v)].concat()
    }

    pub fn obj(d: Vec<u8>) -> Vec<u8> {
        [&b"Objc"[..], &d].concat()
    }

    pub fn list(items: Vec<Vec<u8>>) -> Vec<u8> {
        let mut v = b"VlLs".to_vec();
        v.extend((items.len() as u32).to_be_bytes());
        for i in items {
            v.extend(i);
        }
        v
    }

    pub fn rgb(r: f64, g: f64, b: f64) -> Vec<u8> {
        obj(desc(
            "RGBC",
            &[("Rd  ", doub(r)), ("Grn ", doub(g)), ("Bl  ", doub(b))],
        ))
    }

    #[test]
    fn reads_nested_descriptors() {
        let d = desc(
            "Grdn",
            &[
                ("Angl", unit("#Ang", 90.0)),
                ("Type", enumerated("GrdT", "Lnr ")),
                ("Rvrs", boolean(true)),
                (
                    "Clrs",
                    list(vec![obj(desc(
                        "Clrt",
                        &[("Clr ", rgb(255.0, 10.0, 0.0)), ("Lctn", long(4096))],
                    ))]),
                ),
                ("useLegacy", boolean(false)),
            ],
        );
        let d = read(&d).unwrap();
        assert_eq!(d.class, "Grdn");
        assert_eq!(d.num("Angl"), Some(90.0));
        assert_eq!(d.enumerated("Type"), Some("Lnr "));
        assert_eq!(d.boolean("Rvrs"), Some(true));
        let stop = d.list("Clrs").unwrap()[0].as_obj().unwrap();
        assert_eq!(stop.color("Clr "), Some([255, 10, 0]));
        assert_eq!(stop.num("Lctn"), Some(4096.0));
        assert_eq!(d.boolean("useLegacy"), Some(false));
        let mut versioned = 16u32.to_be_bytes().to_vec();
        versioned.extend(desc("null", &[("Brgh", long(34))]));
        assert_eq!(read_versioned(&versioned).unwrap().num("Brgh"), Some(34.0));
    }

    #[test]
    fn damaged_descriptors_fail_cleanly() {
        let d = desc(
            "Grdn",
            &[("Clrs", list(vec![obj(desc("Clrt", &[("Lctn", long(1))]))]))],
        );
        for cut in 0..d.len() {
            let _ = read(&d[..cut]);
        }
        let mut r = crate::core::LcgRand::new(5);
        for _ in 0..2000 {
            let mut b = d.clone();
            let i = r.rand() as usize % b.len();
            b[i] = r.rand() as u8;
            let _ = read(&b);
        }
        // Deep nesting is refused, not followed.
        let mut deep = desc("x", &[]);
        for _ in 0..100 {
            deep = desc("x", &[("o", obj(deep))]);
        }
        assert!(read(&deep).is_none());
    }
}
