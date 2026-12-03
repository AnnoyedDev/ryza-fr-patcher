use crate::{rd32, Result};

struct Tex {
    start: usize,
    data_start: usize,
    data_end: usize,
}

fn textures(g: &[u8]) -> Result<Vec<Tex>> {
    if g.len() < 28 || &g[..4] != b"GT1G" {
        return Err("not a G1T file".into());
    }
    let total = rd32(g, 8) as usize;
    let hs = rd32(g, 12) as usize;
    let n = rd32(g, 16) as usize;
    if total != g.len() || hs + 4 * n > g.len() {
        return Err("corrupted G1T header".into());
    }
    let offs: Vec<usize> = (0..n).map(|i| hs + rd32(g, hs + 4 * i) as usize).collect();
    let mut v = Vec::with_capacity(n);
    for (i, &o) in offs.iter().enumerate() {
        let end = offs.get(i + 1).copied().unwrap_or(total);
        if o + 8 > end {
            return Err("corrupted G1T texture table".into());
        }
        let ext = if g[o + 7] & 0x10 != 0 { rd32(g, o + 8) as usize } else { 0 };
        if ![0, 0x0c, 0x10, 0x14].contains(&ext) || o + 8 + ext > end {
            return Err(format!("unexpected G1T extended data size 0x{ext:x}"));
        }
        v.push(Tex { start: o, data_start: o + 8 + ext, data_end: end });
    }
    Ok(v)
}

pub fn dds_payload(dds: &[u8]) -> Result<&[u8]> {
    if dds.len() < 128 || &dds[..4] != b"DDS " {
        return Err("not a DDS file".into());
    }
    let skip = if &dds[84..88] == b"DX10" { 148 } else { 128 };
    dds.get(skip..).ok_or_else(|| "truncated DDS".into())
}

fn block_bytes(g1t_type: u8) -> Option<usize> {
    match g1t_type {
        0x06 | 0x59 | 0x60 => Some(8),
        0x07 | 0x08 | 0x5a | 0x5b | 0x5f | 0x61 | 0x62 | 0x66 => Some(16),
        _ => None,
    }
}

fn dds_dims(dds: &[u8]) -> (u32, u32, u32) {
    (rd32(dds, 16), rd32(dds, 12), rd32(dds, 28).max(1))
}

pub fn rebuild(template: &[u8], dds: &[(usize, Vec<u8>)]) -> Result<Vec<u8>> {
    let tex = textures(template)?;
    let hs = rd32(template, 12) as usize;
    let n = tex.len();
    let mut parts: Vec<(Vec<u8>, Vec<u8>)> = tex
        .iter()
        .map(|t| {
            (template[t.start..t.data_start].to_vec(), template[t.data_start..t.data_end].to_vec())
        })
        .collect();
    for (idx, file) in dds {
        let (hdr, data) = parts.get_mut(*idx).ok_or(format!("texture {idx:03} does not exist in the original file ({n} textures)"))?;
        let p = dds_payload(file)?;
        if p.len() != data.len() {
            let (w, h, mips) = dds_dims(file);
            let tmips = (hdr[0] >> 4).max(1) as u32;
            let bb = block_bytes(hdr[1]).ok_or(format!("texture {idx:03}: resizing type 0x{:02x} is not supported", hdr[1]))?;
            let expect: usize = (0..mips).map(|m| (((w >> m).max(1) as usize).div_ceil(4)) * (((h >> m).max(1) as usize).div_ceil(4)) * bb).sum();
            if mips != tmips || expect != p.len() {
                return Err(format!(
                    "texture {idx:03}: {w}x{h}, {mips} mipmap(s), {} bytes does not match the original format (type 0x{:02x}, {tmips} mipmap(s)); export the DDS in the same format",
                    p.len(),
                    hdr[1]
                ));
            }
            let ext = hdr.len() - 8;
            if ext >= 0x14 {
                hdr[8 + 12..8 + 16].copy_from_slice(&w.to_le_bytes());
                hdr[8 + 16..8 + 20].copy_from_slice(&h.to_le_bytes());
            } else if w.is_power_of_two() && h.is_power_of_two() {
                hdr[2] = (w.trailing_zeros() as u8) | ((h.trailing_zeros() as u8) << 4);
            } else {
                return Err(format!("texture {idx:03}: {w}x{h} must be a power of two for this file"));
            }
        }
        *data = p.to_vec();
    }
    let first = tex.first().map_or(template.len(), |t| t.start);
    let mut out = template[..first].to_vec();
    let mut pos = first;
    for (i, (h, d)) in parts.iter().enumerate() {
        out[hs + 4 * i..hs + 4 * i + 4].copy_from_slice(&((pos - hs) as u32).to_le_bytes());
        pos += h.len() + d.len();
    }
    for (h, d) in &parts {
        out.extend_from_slice(h);
        out.extend_from_slice(d);
    }
    let total = out.len() as u32;
    out[8..12].copy_from_slice(&total.to_le_bytes());
    Ok(out)
}

pub fn count(g: &[u8]) -> Result<usize> {
    textures(g).map(|t| t.len())
}
