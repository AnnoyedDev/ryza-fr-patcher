use crate::Result;

#[derive(Clone, Debug, PartialEq)]
pub struct Glyph {
    pub ch: char,
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
    pub top: i32,
    pub left: i32,
    pub right: i32,
}

#[derive(Clone, Debug)]
pub struct FontTable {
    pub name: String,
    pub offset: u32,
    pub count: u32,
    pub glyphs: Vec<Glyph>,
}

pub fn utf8_id(c: char) -> u32 {
    let mut b = [0u8; 4];
    c.encode_utf8(&mut b).bytes().fold(0u32, |a, x| a << 8 | x as u32)
}

fn num(v: &str) -> Result<i64> {
    let v = v.trim();
    if let Some(h) = v.strip_prefix("0x").or_else(|| v.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).map_err(|e| format!("{v}: {e}"))
    } else {
        v.parse().map_err(|e| format!("{v}: {e}"))
    }
}

pub fn parse_yaml(text: &str) -> Result<Vec<FontTable>> {
    let mut tables: Vec<FontTable> = Vec::new();
    let mut cur: Option<Glyph> = None;
    for (ln, raw) in text.lines().enumerate() {
        let err = |m: String| format!("ryzadx_table.yaml line {}: {m}", ln + 1);
        let line = raw.trim().trim_start_matches("- ").trim();
        let Some((k, v)) = line.split_once(':') else { continue };
        let k = k.trim();
        let v = v.trim();
        let v = if k == "char" { v } else { v.split('#').next().unwrap().trim() };
        match k {
            "fontfile" => tables.push(FontTable { name: v.to_string(), offset: 0, count: 0, glyphs: vec![] }),
            "OffsetFromExe" | "GlyphNumber" | "char" | "pos_x" | "pos_y" | "width" | "heigh" | "height" | "top" | "left" | "right" => {
                let t = tables.last_mut().ok_or_else(|| err("value before fontfile".into()))?;
                match k {
                    "OffsetFromExe" => t.offset = num(v).map_err(err)? as u32,
                    "GlyphNumber" => t.count = num(v).map_err(err)? as u32,
                    "char" => {
                        if let Some(g) = cur.take() {
                            t.glyphs.push(g);
                        }
                        let ch = v.chars().next().ok_or_else(|| err("empty char".into()))?;
                        cur = Some(Glyph { ch, x: 0, y: 0, w: 0, h: 0, top: 0, left: 0, right: 0 });
                    }
                    _ => {
                        let g = cur.as_mut().ok_or_else(|| err(format!("{k} before char")))?;
                        let n = num(v).map_err(err)?;
                        match k {
                            "pos_x" => g.x = n as u16,
                            "pos_y" => g.y = n as u16,
                            "width" => g.w = n as u16,
                            "heigh" | "height" => g.h = n as u16,
                            "top" => g.top = n as i32,
                            "left" => g.left = n as i32,
                            _ => g.right = n as i32,
                        }
                    }
                }
            }
            _ => {}
        }
        if k == "fontfile" {
            if let (Some(g), Some(t)) = (cur.take(), tables.iter_mut().rev().nth(1)) {
                t.glyphs.push(g);
            }
        }
    }
    if let (Some(g), Some(t)) = (cur.take(), tables.last_mut()) {
        t.glyphs.push(g);
    }
    for t in &tables {
        if t.offset == 0 || t.count == 0 {
            return Err(format!("ryzadx_table.yaml: font {} needs OffsetFromExe and GlyphNumber", t.name));
        }
    }
    Ok(tables)
}

fn is_char_id(id: u32) -> bool {
    let b = id.to_be_bytes();
    let s = &b[b.iter().position(|&x| x != 0).unwrap_or(3)..];
    std::str::from_utf8(s).is_ok_and(|t| t.chars().count() == 1)
}

pub fn table_len(data: &[u8], max: usize) -> usize {
    let mut prev = None;
    for i in 0..max.min(data.len() / 28) {
        let id = u32::from_le_bytes(data[i * 28..i * 28 + 4].try_into().unwrap());
        if (i > 0 && !is_char_id(id)) || prev.is_some_and(|p| id <= p) {
            return i;
        }
        prev = Some(id);
    }
    max.min(data.len() / 28)
}

pub fn apply(table: &mut [u8], glyphs: &[Glyph], used: &std::collections::HashSet<u32>) -> Result<()> {
    let n = table.len() / 28;
    let rd = |t: &[u8], i: usize| u32::from_le_bytes(t[i * 28..i * 28 + 4].try_into().unwrap());
    let ids: Vec<u32> = (0..n).map(|i| rd(table, i)).collect();
    let wanted: Vec<u32> = glyphs.iter().map(|g| utf8_id(g.ch)).collect();
    let mut spare: Vec<usize> =
        (0..n).filter(|&i| (0xE4B880..=0xE9BFBF).contains(&ids[i]) && !wanted.contains(&ids[i]) && !used.contains(&ids[i])).collect();
    for (g, id) in glyphs.iter().zip(&wanted) {
        let i = match ids.iter().position(|x| x == id) {
            Some(i) => i,
            None => spare.pop().ok_or("no free glyph record left in the font table")?,
        };
        let r = &mut table[i * 28..i * 28 + 28];
        r[0..4].copy_from_slice(&id.to_le_bytes());
        r[4..6].copy_from_slice(&g.x.to_le_bytes());
        r[6..8].copy_from_slice(&g.y.to_le_bytes());
        r[8..10].copy_from_slice(&g.w.to_le_bytes());
        r[10..12].copy_from_slice(&g.h.to_le_bytes());
        r[12..16].copy_from_slice(&g.left.to_le_bytes());
        r[16..20].copy_from_slice(&g.top.to_le_bytes());
        r[20..24].copy_from_slice(&g.right.to_le_bytes());
        r[24..28].copy_from_slice(&0i32.to_le_bytes());
    }
    let mut recs: Vec<[u8; 28]> = table.chunks_exact(28).map(|c| c.try_into().unwrap()).collect();
    recs.sort_by_key(|r| u32::from_le_bytes(r[0..4].try_into().unwrap()));
    if recs.windows(2).any(|w| w[0][0..4] == w[1][0..4]) {
        return Err("duplicate glyph ids after patching".into());
    }
    for (i, r) in recs.iter().enumerate() {
        table[i * 28..i * 28 + 28].copy_from_slice(r);
    }
    Ok(())
}

pub fn serialize(tables: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut out = b"RFG1".to_vec();
    out.extend((tables.len() as u32).to_le_bytes());
    for (off, recs) in tables {
        out.extend(off.to_le_bytes());
        out.extend(((recs.len() / 28) as u32).to_le_bytes());
        out.extend(recs);
    }
    out
}

#[cfg(test)]
mod t {
    use super::*;
    #[test]
    fn ids() {
        assert_eq!(utf8_id('é'), 0xC3A9);
        assert_eq!(utf8_id('A'), 0x41);
        assert_eq!(utf8_id('＞'), 0xEFBC9E);
    }
    #[test]
    fn yaml_and_apply() {
        let y = "---\nfontfile: X.g1t\nOffsetFromExe: 0x10\nGlyphNumber: 3\nReplacedChar:\n  - char:   é\n  - pos_x:  1\n  - pos_y:  2\n  - width:  3\n  - heigh:  4\n  - top:    5\n  - left:   -1\n  - right:  6\n\n  - char:   ° # comment\n  - pos_x:  9\n  - pos_y:  9\n  - width:  9\n  - heigh:  9\n  - top:    9\n  - left:   9\n  - right:  9\n...\n";
        let t = parse_yaml(y).unwrap();
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].offset, 0x10);
        assert_eq!(t[0].glyphs.len(), 2);
        assert_eq!(t[0].glyphs[0], Glyph { ch: 'é', x: 1, y: 2, w: 3, h: 4, top: 5, left: -1, right: 6 });
        let mut tab = vec![0u8; 5 * 28];
        for (i, id) in [0x41u32, 0xC2B0, 0xD091, 0xE4B881, 0xE4B8AD].iter().enumerate() {
            tab[i * 28..i * 28 + 4].copy_from_slice(&id.to_le_bytes());
        }
        apply(&mut tab, &t[0].glyphs, &[utf8_id('中')].into_iter().collect()).unwrap();
        let ids: Vec<u32> = tab.chunks(28).map(|c| u32::from_le_bytes(c[0..4].try_into().unwrap())).collect();
        assert_eq!(ids, vec![0x41, 0xC2B0, 0xC3A9, 0xD091, 0xE4B8AD]);
        assert_eq!(u16::from_le_bytes([tab[28 + 4], tab[28 + 5]]), 9);
        assert_eq!(i32::from_le_bytes(tab[2 * 28 + 12..2 * 28 + 16].try_into().unwrap()), -1);
    }
}
