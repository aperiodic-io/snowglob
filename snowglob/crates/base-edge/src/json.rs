//! JSON values: what clients send and what they are answered. Parsing refuses what readers take differently (duplicate names
//! aside, where the last one counts), and nests at most 64 levels.
use serde::de::{self, DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};
use serde::ser::{Serialize, Serializer};

#[derive(Clone, Debug, PartialEq)]
pub enum J {
    Null,
    Bool(bool),
    Int(i64),
    Num(f64),
    Str(String),
    Arr(Vec<J>),
    Obj(Vec<(String, J)>),
}
macro_rules! from { ($($t:ty => $e:expr),* $(,)?) => { $(impl From<$t> for J { fn from(v: $t) -> J { let f: fn($t) -> J = $e; f(v) } })* } }
from! {
    bool => J::Bool, i64 => J::Int, f64 => J::Num, String => J::Str,
    u64 => |v| J::Int(v.min(i64::MAX as u64) as i64), usize => |v| J::Int(v as i64), i32 => |v| J::Int(v as i64),
    u32 => |v| J::Int(v as i64), u16 => |v| J::Int(v as i64), &str => |v| J::Str(v.into()), Vec<J> => J::Arr,
}
impl<T: Into<J>> From<Option<T>> for J {
    fn from(v: Option<T>) -> J {
        v.map_or(J::Null, Into::into)
    }
}
/// `obj!{"a" => 1, "b" => "x"}`
#[macro_export]
macro_rules! obj { ($($k:expr => $v:expr),* $(,)?) => { $crate::json::J::Obj(vec![$(($k.to_string(), $crate::json::J::from($v))),*]) } }

impl J {
    pub fn get(&self, k: &str) -> &J {
        match self {
            J::Obj(v) => v.iter().rev().find(|(n, _)| n == k).map_or(&J::Null, |(_, v)| v),
            _ => &J::Null,
        }
    }
    pub fn str(&self) -> Option<&str> {
        if let J::Str(s) = self {
            Some(s)
        } else {
            None
        }
    }
    pub fn u64(&self) -> Option<u64> {
        match self {
            J::Int(i) => u64::try_from(*i).ok(),
            J::Num(f) if *f >= 0.0 && f.fract() == 0.0 && *f < 9e15 => Some(*f as u64),
            _ => None,
        }
    }
    pub fn bool(&self) -> bool {
        *self == J::Bool(true)
    }
    pub fn arr(&self) -> &[J] {
        if let J::Arr(v) = self {
            v
        } else {
            &[]
        }
    }
    /// An object with string values, or `None` if it is anything else. Null counts as empty.
    pub fn str_map(&self) -> Option<Vec<(String, String)>> {
        match self {
            J::Null => Some(vec![]),
            J::Obj(v) => v.iter().map(|(k, v)| Some((k.clone(), v.str()?.to_string()))).collect(),
            _ => None,
        }
    }
    pub fn push(&mut self, k: &str, v: impl Into<J>) {
        if let J::Obj(o) = self {
            o.push((k.into(), v.into()))
        }
    }
    /// What the body of a request is. Names may come twice, then the last one counts; 64 levels around a value are the most.
    pub fn parse(s: &[u8]) -> Result<J, String> {
        let mut d = serde_json::Deserializer::from_slice(s);
        let v = Within(65).deserialize(&mut d).and_then(|v| d.end().map(|_| v));
        v.map_err(|e| format!("not JSON: {e}"))
    }
}
impl std::fmt::Display for J {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&serde_json::to_string(self).map_err(|_| std::fmt::Error)?)
    }
}
impl Serialize for J {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            J::Null => s.serialize_unit(),
            J::Bool(b) => s.serialize_bool(*b),
            J::Int(i) => s.serialize_i64(*i),
            // 2 and not 2.0, which some take for another kind of number.
            J::Num(f) if f.fract() == 0. && f.abs() < 9e15 => s.serialize_i64(*f as i64),
            J::Num(f) => s.serialize_f64(*f),
            J::Str(t) => s.serialize_str(t),
            J::Arr(v) => s.collect_seq(v),
            J::Obj(v) => s.collect_map(v.iter().map(|(k, v)| (k, v))),
        }
    }
}
/// Reads a value of at most so many levels.
struct Within(u32);
impl Within {
    fn less<E: de::Error>(&self) -> Result<Within, E> {
        self.0.checked_sub(1).map(Within).ok_or_else(|| E::custom("nested too deeply"))
    }
}
impl<'de> DeserializeSeed<'de> for Within {
    type Value = J;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<J, D::Error> {
        d.deserialize_any(self)
    }
}
impl<'de> Visitor<'de> for Within {
    type Value = J;
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a value")
    }
    fn visit_unit<E>(self) -> Result<J, E> {
        Ok(J::Null)
    }
    fn visit_bool<E>(self, v: bool) -> Result<J, E> {
        Ok(J::Bool(v))
    }
    fn visit_i64<E>(self, v: i64) -> Result<J, E> {
        Ok(J::Int(v))
    }
    fn visit_u64<E>(self, v: u64) -> Result<J, E> {
        Ok(i64::try_from(v).map_or(J::Num(v as f64), J::Int))
    }
    fn visit_f64<E>(self, v: f64) -> Result<J, E> {
        Ok(J::Num(v))
    }
    fn visit_str<E>(self, v: &str) -> Result<J, E> {
        Ok(J::Str(v.into()))
    }
    fn visit_string<E>(self, v: String) -> Result<J, E> {
        Ok(J::Str(v))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<J, A::Error> {
        let mut v = vec![];
        while let Some(x) = a.next_element_seed(self.less()?)? {
            v.push(x);
        }
        Ok(J::Arr(v))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<J, A::Error> {
        let mut v = vec![];
        while let Some(k) = a.next_key()? {
            v.push((k, a.next_value_seed(self.less()?)?));
        }
        Ok(J::Obj(v))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn json() {
        let t = r#"{"a":[1,-2,3.5,true,null],"s":"q\"\\\n\u00e9\ud83d\ude00","o":{}}"#;
        let v = J::parse(t.as_bytes()).unwrap();
        assert_eq!(v.get("s").str(), Some("q\"\\\né😀"));
        assert_eq!(J::parse(v.to_string().as_bytes()).unwrap(), v);
        for bad in ["", "{", "[1,", "\"\\u12\"", "{\"a\"1}", "tru", "[1]x", "{,}", "\"\\ud83d", "\"\u{1}\""] {
            assert!(J::parse(bad.as_bytes()).is_err(), "{bad}");
        }
        assert!(J::parse("[".repeat(100_000).as_bytes()).is_err());
        // What some readers take and others don't, or take for something else, is refused.
        for bad in
            ["01", "1.", ".5", "+1", "1e999", "NaN", r#""\ud83d""#, r#""\ude00""#, "\u{feff}1", "[1,]", "{\"a\":1,}", "'a'", "1 // one"]
        {
            assert!(J::parse(bad.as_bytes()).is_err(), "{bad}");
        }
        assert!(J::parse(b"\"\xed\xa0\x80\"").is_err(), "not UTF-8");
        let nested = |n: usize| J::parse(("[".repeat(n) + &"]".repeat(n)).as_bytes()).is_ok();
        assert!(nested(65) && !nested(66));
        assert_eq!(J::parse(br#"{"b":1,"a":2,"b":3}"#).unwrap().get("b").u64(), Some(3), "the last one counts");
        let v = J::parse(b"[9223372036854775807,9223372036854775808,2.0,-0,1e3]").unwrap();
        assert_eq!(v.arr().iter().map(J::u64).collect::<Vec<_>>(), [Some(i64::MAX as u64), None, Some(2), Some(0), Some(1000)]);
        assert_eq!(obj! {"z" => 2.0, "a" => 0.5, "n" => f64::NAN}.to_string(), r#"{"z":2,"a":0.5,"n":null}"#, "in this order");
    }
}
