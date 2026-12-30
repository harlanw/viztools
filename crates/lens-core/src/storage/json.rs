use crate::{Error, Result};
use std::{
    collections::BTreeMap,
    fmt::{self, Write},
    ops::Index,
};

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Value {
    #[default]
    Null,
    Bool(bool),
    UInt(u64),
    Float(f64),
    Text(String),
    Array(Vec<Value>),
    Object(BTreeMap<String, Value>),
}

#[macro_export]
macro_rules! object {
    ($($k:expr => $v:expr),* $(,)?) => {{
        let mut object = $crate::Value::object();
        $(object.set($k, $v);)*
        object
    }};
}

impl From<String> for Value {
    fn from(v: String) -> Self {
        Self::Text(v)
    }
}
impl From<&str> for Value {
    fn from(v: &str) -> Self {
        Self::Text(v.to_owned())
    }
}
impl From<&String> for Value {
    fn from(v: &String) -> Self {
        Self::Text(v.clone())
    }
}
impl From<&Value> for Value {
    fn from(v: &Value) -> Self {
        v.clone()
    }
}
impl From<bool> for Value {
    fn from(v: bool) -> Self {
        Self::Bool(v)
    }
}
impl From<u64> for Value {
    fn from(v: u64) -> Self {
        Self::UInt(v)
    }
}
impl From<usize> for Value {
    fn from(v: usize) -> Self {
        Self::UInt(v as u64)
    }
}
impl From<f64> for Value {
    fn from(v: f64) -> Self {
        Self::Float(v)
    }
}
impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(v: Option<T>) -> Self {
        v.map_or(Self::Null, Into::into)
    }
}
impl<T: Into<Value>> From<Vec<T>> for Value {
    fn from(v: Vec<T>) -> Self {
        Self::array(v)
    }
}
impl Index<&str> for Value {
    type Output = Value;
    fn index(&self, k: &str) -> &Value {
        self.get(k).unwrap_or(&Value::Null)
    }
}

impl Value {
    pub fn parse(input: &str) -> Result<Self> {
        let mut parser = Parser { input, pos: 0 };
        let value = parser.value(0)?;
        parser.skip();
        if parser.pos != input.len() {
            return Err(parser.error("trailing input"));
        }
        Ok(value)
    }
    pub fn object() -> Self {
        Self::Object(BTreeMap::new())
    }
    pub fn array<T: Into<Value>>(items: impl IntoIterator<Item = T>) -> Self {
        Self::Array(items.into_iter().map(Into::into).collect())
    }
    pub fn get(&self, key: &str) -> Option<&Self> {
        match self {
            Self::Object(m) => m.get(key),
            _ => None,
        }
    }
    pub fn set(&mut self, key: impl Into<String>, value: impl Into<Self>) {
        let Self::Object(m) = self else {
            panic!("set requires an object")
        };
        m.insert(key.into(), value.into());
    }
    pub fn extend(&mut self, other: Self) {
        let (Self::Object(m), Self::Object(n)) = (self, other) else {
            panic!("extend requires objects")
        };
        m.extend(n);
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Text(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Self::UInt(n) => Some(*n),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::UInt(n) => Some(*n as f64),
            Self::Float(n) => Some(*n),
            _ => None,
        }
    }
    pub fn as_array(&self) -> Result<&[Value]> {
        match self {
            Self::Array(a) => Ok(a),
            _ => Err(Error::report("Expected array")),
        }
    }
    pub fn as_object(&self) -> Result<&BTreeMap<String, Value>> {
        match self {
            Self::Object(m) => Ok(m),
            _ => Err(Error::report("Expected object")),
        }
    }
    pub fn text(&self, key: &str) -> Result<&str> {
        self[key]
            .as_str()
            .ok_or_else(|| Error::report(format!("Expected string '{key}'")))
    }
    pub fn uint(&self, key: &str) -> Result<u64> {
        self[key]
            .as_u64()
            .ok_or_else(|| Error::report(format!("Expected nonnegative integer '{key}'")))
    }
    pub fn rows(&self, key: &str) -> Result<&[Value]> {
        self[key]
            .as_array()
            .map_err(|_| Error::report(format!("Expected array '{key}'")))
    }
}

fn quote(f: &mut fmt::Formatter<'_>, text: &str) -> fmt::Result {
    f.write_char('"')?;
    for c in text.chars() {
        match c {
            '"' => f.write_str("\\\"")?,
            '\\' => f.write_str("\\\\")?,
            '\n' => f.write_str("\\n")?,
            '\r' => f.write_str("\\r")?,
            '\t' => f.write_str("\\t")?,
            '\0'..='\x1f' => write!(f, "\\u{:04x}", c as u32)?,
            _ => f.write_char(c)?,
        }
    }
    f.write_char('"')
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Null => f.write_str("null"),
            Self::Bool(b) => write!(f, "{b}"),
            Self::UInt(n) => write!(f, "{n}"),
            Self::Float(n) if n.is_finite() => write!(f, "{n}"),
            Self::Float(_) => Err(fmt::Error),
            Self::Text(s) => quote(f, s),
            Self::Array(items) => {
                f.write_char('[')?;
                for (i, v) in items.iter().enumerate() {
                    if i > 0 {
                        f.write_char(',')?;
                    }
                    write!(f, "{v}")?;
                }
                f.write_char(']')
            }
            Self::Object(fields) => {
                f.write_char('{')?;
                for (i, (key, v)) in fields.iter().enumerate() {
                    if i > 0 {
                        f.write_char(',')?;
                    }
                    quote(f, key)?;
                    write!(f, ":{v}")?;
                }
                f.write_char('}')
            }
        }
    }
}

struct Parser<'a> {
    input: &'a str,
    pos: usize,
}

impl Parser<'_> {
    fn error(&self, msg: &str) -> Error {
        Error::report(format!("JSON at byte {}: {msg}", self.pos))
    }
    fn next(&self) -> Option<u8> {
        self.input.as_bytes().get(self.pos).copied()
    }
    fn take(&mut self, byte: u8) -> bool {
        if self.next() != Some(byte) {
            return false;
        }
        self.pos += 1;
        true
    }
    fn skip(&mut self) {
        while matches!(self.next(), Some(b' ' | b'\r' | b'\n' | b'\t')) {
            self.pos += 1;
        }
    }
    fn value(&mut self, depth: usize) -> Result<Value> {
        if depth > 128 {
            return Err(self.error("excessive nesting"));
        }
        self.skip();
        match self.next() {
            Some(b'"') => Ok(Value::Text(self.string()?)),
            Some(b'{') => {
                self.pos += 1;
                let mut fields = BTreeMap::new();
                self.skip();
                if !self.take(b'}') {
                    loop {
                        self.skip();
                        let name = self.string()?;
                        self.skip();
                        if !self.take(b':') {
                            return Err(self.error("expected colon"));
                        }
                        let val = self.value(depth + 1)?;
                        if fields.insert(name, val).is_some() {
                            return Err(self.error("duplicate key"));
                        }
                        self.skip();
                        if self.take(b'}') {
                            break;
                        }
                        if !self.take(b',') {
                            return Err(self.error("expected comma"));
                        }
                    }
                }
                Ok(Value::Object(fields))
            }
            Some(b'[') => {
                self.pos += 1;
                let mut items = Vec::new();
                self.skip();
                if !self.take(b']') {
                    loop {
                        items.push(self.value(depth + 1)?);
                        self.skip();
                        if self.take(b']') {
                            break;
                        }
                        if !self.take(b',') {
                            return Err(self.error("expected comma"));
                        }
                    }
                }
                Ok(Value::Array(items))
            }
            Some(b'-' | b'0'..=b'9') => self.number(),
            _ => {
                for (literal, val) in [
                    ("null", Value::Null),
                    ("false", false.into()),
                    ("true", true.into()),
                ] {
                    if self.input[self.pos..].starts_with(literal) {
                        self.pos += literal.len();
                        return Ok(val);
                    }
                }
                Err(self.error("expected value"))
            }
        }
    }
    fn digits(&mut self) -> Result<()> {
        let start = self.pos;
        while matches!(self.next(), Some(b'0'..=b'9')) {
            self.pos += 1;
        }
        if start == self.pos {
            return Err(self.error("expected digit"));
        }
        Ok(())
    }
    fn number(&mut self) -> Result<Value> {
        let start = self.pos;
        self.take(b'-');
        if !self.take(b'0') {
            self.digits()?;
        }
        if self.take(b'.') {
            self.digits()?;
        }
        if self.take(b'e') || self.take(b'E') {
            if !self.take(b'+') {
                self.take(b'-');
            }
            self.digits()?;
        }
        let s = &self.input[start..self.pos];
        if let Ok(n) = s.parse::<u64>() {
            return Ok(Value::UInt(n));
        }
        match s.parse::<f64>() {
            Ok(n) if n.is_finite() => Ok(Value::Float(n)),
            _ => Err(self.error("invalid number")),
        }
    }
    fn code_unit(&mut self) -> Result<u32> {
        let mut n = 0;
        for _ in 0..4 {
            let digit = self
                .next()
                .and_then(|b| (b as char).to_digit(16))
                .ok_or_else(|| self.error("invalid unicode escape"))?;
            self.pos += 1;
            n = n * 16 + digit;
        }
        Ok(n)
    }
    fn unicode(&mut self) -> Result<char> {
        let mut code = self.code_unit()?;
        if (0xd800..=0xdbff).contains(&code) {
            if !(self.take(b'\\') && self.take(b'u')) {
                return Err(self.error("missing surrogate"));
            }
            let low = self.code_unit()?;
            if !(0xdc00..=0xdfff).contains(&low) {
                return Err(self.error("bad surrogate"));
            }
            code = 0x10000 + ((code - 0xd800) << 10) + low - 0xdc00;
        }
        char::from_u32(code).ok_or_else(|| self.error("invalid code point"))
    }
    fn string(&mut self) -> Result<String> {
        if !self.take(b'"') {
            return Err(self.error("expected string"));
        }
        let mut out = String::new();
        loop {
            let start = self.pos;
            while let Some(32..=33 | 35..=91 | 93..=255) = self.next() {
                self.pos += 1;
            }
            out.push_str(&self.input[start..self.pos]);
            if self.take(b'"') {
                return Ok(out);
            }
            if !self.take(b'\\') {
                return Err(self.error("invalid string"));
            }
            let escape = self.next().ok_or_else(|| self.error("missing escape"))?;
            self.pos += 1;
            out.push(match escape {
                b'"' | b'/' | b'\\' => escape as char,
                b'n' => '\n',
                b'r' => '\r',
                b't' => '\t',
                b'f' => '\x0c',
                b'b' => '\x08',
                b'u' => self.unicode()?,
                _ => return Err(self.error("invalid escape")),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unicode_and_large_counts() {
        let text = r#"{"a":["a\uD83D\uDE80\tα\\\"",18446744073709551615,-0.25e2,true,null]}"#;
        let v = Value::parse(text).unwrap();
        assert_eq!(v.rows("a").unwrap()[0].as_str(), Some("a🚀\tα\\\""));
        assert_eq!(v.rows("a").unwrap()[1].as_u64(), Some(u64::MAX));
        assert_eq!(Value::parse(&v.to_string()).unwrap(), v);
    }
    #[test]
    fn invalid_input() {
        for s in [
            "01",
            "1.",
            "[0,]",
            "1e",
            "true false",
            "1e999",
            r#""\ud800""#,
            r#"{"a":1,"a":2}"#,
        ] {
            assert!(Value::parse(s).is_err(), "{s}");
        }
    }
}
