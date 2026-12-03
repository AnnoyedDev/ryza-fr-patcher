use crate::hexjson::{self, u32_of};
use crate::Result;
use serde_json::Value;

pub fn from_json(text: &str) -> Result<(String, Vec<u8>)> {
    let j = hexjson::parse(text)?;
    if u32_of(&j, "json_version") != 2 {
        return Err("unsupported gust_ebm JSON (json_version must be 2)".into());
    }
    let name = j.get("name").and_then(Value::as_str).ok_or("missing \"name\"")?.to_string();
    let nb = u32_of(&j, "nb_messages") as i32;
    let msgs = j.get("messages").and_then(Value::as_array).ok_or("missing \"messages\"")?;
    if msgs.len() != nb.unsigned_abs() as usize {
        return Err(format!("{name}: nb_messages ({nb}) does not match the messages array ({})", msgs.len()));
    }
    let mut out = Vec::new();
    out.extend(nb.to_le_bytes());
    let arr = |m: &Value, k: &str| -> Vec<u32> {
        m.get(k).and_then(Value::as_array).map(|a| a.iter().map(|x| x.as_u64().unwrap_or(0) as u32).collect()).unwrap_or_default()
    };
    for m in msgs {
        let s = m.get("msg_string").and_then(Value::as_str).ok_or(format!("{name}: message without msg_string"))?;
        let mut h = vec![
            u32_of(m, "type"),
            u32_of(m, "voice_id"),
            u32_of(m, "unknown1"),
            u32_of(m, "name_id"),
            u32_of(m, "extra_id"),
            u32_of(m, "expr_id"),
        ];
        h.extend(arr(m, "duration1"));
        h.extend([u32_of(m, "msg_id"), u32_of(m, "unknown2"), s.len() as u32 + 1]);
        for v in h {
            out.extend(v.to_le_bytes());
        }
        out.extend(s.as_bytes());
        out.push(0);
        for v in arr(m, "duration2") {
            out.extend(v.to_le_bytes());
        }
    }
    for v in arr(&j, "extra_data") {
        out.extend(v.to_le_bytes());
    }
    Ok((name, out))
}

pub fn strings(ebm: &[u8]) -> Result<Vec<String>> {
    let nb = i32::from_le_bytes(ebm.get(..4).ok_or("truncated")?.try_into().unwrap()).unsigned_abs() as usize;
    let mut p = 4;
    let mut v = Vec::with_capacity(nb);
    for _ in 0..nb {
        let len = crate::rd32(ebm.get(..p + 36).ok_or("truncated")?, p + 32) as usize;
        let s = ebm.get(p + 36..p + 36 + len).ok_or("truncated")?;
        v.push(String::from_utf8_lossy(&s[..len.saturating_sub(1)]).into_owned());
        p += 36 + len;
    }
    Ok(v)
}
