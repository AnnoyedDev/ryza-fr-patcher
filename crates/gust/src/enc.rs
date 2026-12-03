use crate::Result;

pub struct Seeds {
    pub main: [u32; 3],
    pub table: [u32; 3],
    pub length: [u32; 3],
    pub fence: u16,
}

pub const A21: Seeds = Seeds {
    main: [0x6d3f, 0xcb53, 0x74b9],
    table: [0xa83b, 0xb11d, 0x88a5],
    length: [0x1d, 0x13, 0x0b],
    fence: 0x0a31,
};

const HDR: usize = 0x10;
const FOOTER: usize = 0x10;
const RANDOM_CONSTANT: u32 = 0x3b9a73c9;
const RANDOM_INCREMENT: u32 = 0x2f09;

struct Rng([u32; 2]);
impl Rng {
    fn new(r0: u32, r1: u32) -> Rng {
        Rng([RANDOM_CONSTANT.wrapping_add(r0), r1])
    }
    fn next(&mut self) -> u32 {
        self.0[1] = self.0[0].wrapping_mul(self.0[1]).wrapping_add(RANDOM_INCREMENT);
        self.0[1]
    }
    fn u15(&mut self) -> u16 {
        ((self.next() >> 16) & 0x7fff) as u16
    }
    fn u16(&mut self) -> u16 {
        (self.next() >> 16) as u16
    }
}

fn be16(b: &[u8], o: usize) -> u16 {
    u16::from_be_bytes([b[o], b[o + 1]])
}
fn be32(b: &[u8], o: usize) -> u32 {
    u32::from_be_bytes(b[o..o + 4].try_into().unwrap())
}

fn bit_scrambler(rng: &mut Rng, mut chunk: &mut [u8], slice_size: usize, descramble: bool) {
    let mut table_size = slice_size << 3;
    let mut base = vec![0u16; table_size];
    let mut scr = vec![0u16; table_size];
    while !chunk.is_empty() {
        table_size = table_size.min(chunk.len() << 3);
        for (i, v) in base.iter_mut().take(table_size).enumerate() {
            *v = i as u16;
        }
        for i in 0..table_size {
            let x = rng.u15() as usize % (table_size - i);
            scr[i] = base[x];
            base.copy_within(x + 1..table_size - i, x);
        }
        let n = table_size.min(chunk.len() << 3) as i64;
        let (mut i, step) = if descramble { (0i64, 2i64) } else { (n - 2, -2i64) };
        while i >= 0 && i < n {
            let (a, b) = (scr[i as usize], scr[i as usize + 1]);
            let (p0, b0, p1, b1) = ((a >> 3) as usize, a & 7, (b >> 3) as usize, b & 7);
            let v0 = (chunk[p0] >> b0) & 1;
            let v1 = (chunk[p1] >> b1) & 1;
            chunk[p0] = (chunk[p0] & !(1 << b0)) | (v1 << b0);
            chunk[p1] = (chunk[p1] & !(1 << b1)) | (v0 << b1);
            i += step;
        }
        let adv = slice_size.min(chunk.len());
        chunk = &mut chunk[adv..];
    }
}

fn fenced_scrambler(rng: &mut Rng, buf: &mut [u8], fence: u16, descramble: bool) {
    let mut i = 0;
    while i + 1 < buf.len() {
        let x = rng.u15();
        let mut w = be16(buf, i);
        let hit = (x as u32 % (fence as u32 * 2)) >= fence as u32;
        if descramble {
            if hit {
                w ^= x;
            }
            w = w.wrapping_sub(x);
        } else {
            w = w.wrapping_add(x);
            if hit {
                w ^= x;
            }
        }
        buf[i..i + 2].copy_from_slice(&w.to_be_bytes());
        i += 2;
    }
}

fn rotating_scrambler(rng: &mut Rng, buf: &mut [u8], s: &Seeds) {
    let mut table = s.table;
    let (mut idx, mut fudge, mut done) = (0usize, 0u32, 0u32);
    for b in buf.iter_mut() {
        *b ^= rng.u16() as u8;
        done += 1;
        if done >= s.length[idx] + fudge {
            table[idx] = rng.0[1];
            idx += 1;
            if idx >= 3 {
                idx = 0;
                fudge += 1;
            }
            rng.0[1] = table[idx];
            done = 0;
        }
    }
}

fn adler32(d: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in d {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}
fn checksum_sub(b: &[u8]) -> u32 {
    (0..b.len() & !3).step_by(4).fold(0u32, |c, i| c.wrapping_sub(be32(b, i)))
}
fn checksum_xor(b: &[u8]) -> u32 {
    (0..b.len() & !3).step_by(4).fold(0u32, |c, i| c ^ !be32(b, i))
}

fn glaze(src: &[u8]) -> Result<Vec<u8>> {
    let n = src.len();
    if n < 14 {
        return Err("cannot encode files smaller than 14 bytes".into());
    }
    let short_last = n % 256 <= 14;
    let mut blocks = n.div_ceil(256);
    if short_last {
        blocks -= 1;
    }
    let bits = (5 * blocks).div_ceil(8);
    let mut out = Vec::with_capacity(16 + bits + n + blocks);
    out.extend((n as u32).to_be_bytes());
    out.extend(((bits + 4) as u32).to_be_bytes());
    out.extend((blocks as u32).to_be_bytes());
    let pat = [0x39u8, 0xce, 0x73, 0x9c, 0xe7];
    let mut bs: Vec<u8> = (0..bits).map(|i| pat[i % 5]).collect();
    let tail = (5 * blocks) % 8;
    if tail != 0 {
        *bs.last_mut().unwrap() &= 0xffu8 << (8 - tail);
    }
    out.extend(bs);
    out.extend((n as u32).to_be_bytes());
    out.extend_from_slice(src);
    out.extend((blocks as u32).to_be_bytes());
    out.extend(std::iter::repeat_n((256 - 14) as u8, blocks - 1));
    out.push(if short_last { ((256 - 14) + n % 256) as u8 } else { (n % 256 - 14) as u8 });
    Ok(out)
}

fn unglaze(src: &[u8]) -> Result<Vec<u8>> {
    let err = || "corrupted glaze stream".to_string();
    let dec_len = be32(src, 0) as usize;
    let bs_len = be32(src, 4) as usize;
    let s = &src[4..];
    if bs_len <= 4 || bs_len + 4 >= src.len() {
        return Err(err());
    }
    let code_len = be32(s, 4) as usize;
    let bits = &s[8..4 + bs_len];
    let (mut pos, mut mask, mut cur) = (0usize, 0u8, 0u8);
    let mut getbit = || -> Option<u32> {
        if mask == 0 {
            cur = *bits.get(pos)?;
            pos += 1;
            mask = 0x80;
        }
        let v = (cur & mask != 0) as u32;
        mask >>= 1;
        Some(v)
    };
    let mut code = Vec::with_capacity(code_len);
    while code.len() < code_len {
        let Some(c) = getbit() else { break };
        if c == 1 {
            code.push(1u8);
            continue;
        }
        let mut l = 0;
        let mut c = 0;
        loop {
            l += 1;
            if l >= 8 {
                break;
            }
            match getbit() {
                Some(0) => continue,
                Some(v) => {
                    c = v;
                    break;
                }
                None => return Err(err()),
            }
        }
        if l < 8 {
            let mut v = c << l;
            let mut extra = 0;
            for _ in 0..l {
                extra = (extra << 1) | getbit().ok_or_else(err)?;
            }
            v |= extra;
            code.push(v as u8);
        } else {
            code.push(0);
        }
    }
    let dpos = 4 + bs_len;
    let dict_len = be32(s, dpos) as usize;
    let dict = s.get(dpos + 4..dpos + 4 + dict_len).ok_or_else(err)?;
    let lpos = dpos + 4 + dict_len;
    let len_len = be32(s, lpos) as usize;
    let lens = s.get(lpos + 4..lpos + 4 + len_len).ok_or_else(err)?;
    let mut out: Vec<u8> = Vec::with_capacity(dec_len);
    let (mut c, mut d, mut l) = (0usize, 0usize, 0usize);
    let g = |v: &[u8], i: &mut usize| -> Result<usize> {
        let x = *v.get(*i).ok_or_else(err)? as usize;
        *i += 1;
        Ok(x)
    };
    while out.len() < dec_len {
        let op = g(&code, &mut c)?;
        let copy_back = |out: &mut Vec<u8>, dist: usize, n: usize| -> Result<()> {
            for _ in 0..n {
                let b = *out.get(out.len().checked_sub(dist).ok_or_else(err)?).ok_or_else(err)?;
                out.push(b);
            }
            Ok(())
        };
        match op {
            1 => out.push(g(dict, &mut d)? as u8),
            2 => {
                let dist = g(&code, &mut c)?;
                copy_back(&mut out, dist, 1)?
            }
            3 => {
                let dist = g(&code, &mut c)?;
                let n = g(&code, &mut c)?;
                copy_back(&mut out, dist + n, n + 1)?
            }
            4 => {
                let n = g(&code, &mut c)?;
                let dist = g(dict, &mut d)? + n;
                copy_back(&mut out, dist, n + 1)?
            }
            5 => {
                let hi = g(&code, &mut c)?;
                let lo = g(dict, &mut d)?;
                let n = g(&code, &mut c)?;
                copy_back(&mut out, (hi << 8 | lo) + n, n + 1)?
            }
            6 => {
                let n = g(&code, &mut c)? + 8;
                for _ in 0..n {
                    out.push(g(dict, &mut d)? as u8);
                }
            }
            7 => {
                let n = g(lens, &mut l)? + 14;
                for _ in 0..n {
                    out.push(g(dict, &mut d)? as u8);
                }
            }
            _ => return Err(err()),
        }
    }
    out.truncate(dec_len);
    Ok(out)
}

pub fn encode(src: &[u8], s: &Seeds) -> Result<Vec<u8>> {
    let payload = glaze(src)?;
    let working = src.len().max(payload.len() + be32(&payload, 8) as usize) as u32;
    let size = payload.len();
    let main_size = (size + 1 + 0xf) & !0xf;
    let mut buf = vec![0u8; main_size + HDR + FOOTER];
    let p = &mut buf[HDR..];
    p[..size].copy_from_slice(&payload);
    let adler = adler32(&payload);
    bit_scrambler(&mut Rng::new(adler, s.main[2]), &mut p[..size.min(0x800)], 0x80, false);
    let c0 = checksum_sub(&p[..size]);
    let c1 = checksum_xor(&p[..size]);
    p[main_size + 4..main_size + 8].copy_from_slice(&c0.to_be_bytes());
    p[main_size + 8..main_size + 12].copy_from_slice(&c1.to_be_bytes());
    p[main_size + 12..main_size + 16].copy_from_slice(&adler.to_be_bytes());
    rotating_scrambler(&mut Rng::new(adler, s.table[0]), &mut p[..size], s);
    p[size] = 0xff;
    let total = main_size + FOOTER;
    fenced_scrambler(&mut Rng::new(0, s.main[1]), &mut p[..total], s.fence, false);
    let tail = total.min(0x800);
    bit_scrambler(&mut Rng::new(0, s.main[0]), &mut p[total - tail..total], 0x100, false);
    buf[0..4].copy_from_slice(&2u32.to_be_bytes());
    buf[4..8].copy_from_slice(&working.to_be_bytes());
    Ok(buf)
}

pub fn decode(src: &[u8], s: &Seeds) -> Result<Vec<u8>> {
    if src.len() % 4 != 0 || src.len() <= HDR + FOOTER || be32(src, 0) != 2 {
        return Err("not a version 2 .e file".into());
    }
    let mut p = src[HDR..].to_vec();
    let n = p.len();
    let tail = n.min(0x800);
    bit_scrambler(&mut Rng::new(0, s.main[0]), &mut p[n - tail..], 0x100, true);
    fenced_scrambler(&mut Rng::new(0, s.main[1]), &mut p, s.fence, true);
    let mut size = n - FOOTER;
    let (c0, c1, c2) = (be32(&p, size + 4), be32(&p, size + 8), be32(&p, size + 12));
    while size > 0 && p[size] != 0xff {
        size -= 1;
    }
    if size < 4 {
        return Err("end marker not found".into());
    }
    rotating_scrambler(&mut Rng::new(c2, s.table[0]), &mut p[..size], s);
    if c0.wrapping_sub(checksum_sub(&p[..size])) != 0 || (c1 ^ checksum_xor(&p[..size])) != 0 {
        return Err("checksum mismatch".into());
    }
    bit_scrambler(&mut Rng::new(c2, s.main[2]), &mut p[..size.min(0x800)], 0x80, true);
    unglaze(&p[..size])
}
