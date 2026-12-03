use crate::Result;
use serde_json::Value;

pub fn parse(text: &str) -> Result<Value> {
    let text = text.trim_start_matches('\u{feff}');
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'"' {
            let start = i;
            i += 1;
            while i < b.len() && b[i] != b'"' {
                i += if b[i] == b'\\' { 2 } else { 1 };
            }
            i += 1;
            out.push_str(&text[start..i.min(b.len())]);
        } else if c == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
        } else if c == b'/' && b.get(i + 1) == Some(&b'*') {
            i += 2;
            while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                i += 1;
            }
            i += 2;
        } else if c == b'0' && matches!(b.get(i + 1), Some(b'x') | Some(b'X')) {
            let s = i + 2;
            i = s;
            while i < b.len() && b[i].is_ascii_hexdigit() {
                i += 1;
            }
            let v = u64::from_str_radix(&text[s..i], 16).map_err(|e| format!("bad hex number: {e}"))?;
            out.push_str(&v.to_string());
        } else {
            let ch = text[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    serde_json::from_str(&out).map_err(|e| format!("JSON: {e}"))
}

pub fn u32_of(v: &Value, key: &str) -> u32 {
    v.get(key).and_then(Value::as_u64).unwrap_or(0) as u32
}

#[cfg(test)]
mod t {
    #[test]
    fn hex_and_comments() {
        let v = super::parse("{\"a\": 0x1F, /* c */ \"b\": \"0x10 // not a comment\" // tail\n}").unwrap();
        assert_eq!(v["a"], 31);
        assert_eq!(v["b"], "0x10 // not a comment");
    }
}
