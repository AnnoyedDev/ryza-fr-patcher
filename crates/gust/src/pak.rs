use crate::{rd32, rd64, Result};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

pub const MASTER_KEY_A27: &[u8; 32] = b"EGkUyYzPidcRx5yTecqk5AYJeSzzc5BR";

const HEADER_SIZE: usize = 16;
const ENTRY_SIZE: usize = 128 + 4 + 32 + 4 + 8 + 8;

pub struct Entry {
    pub path: String,
    size: u32,
    key: [u8; 32],
    offset: u64,
    encoded: bool,
}

pub struct Pak {
    file: File,
    pub entries: Vec<Entry>,
}

fn xor(buf: &mut [u8], key: &[u8; 32]) {
    for (i, b) in buf.iter_mut().enumerate() {
        *b ^= key[i % 32];
    }
}

impl Pak {
    pub fn open(path: &Path) -> Result<Pak> {
        let mut file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut hdr = [0u8; HEADER_SIZE];
        file.read_exact(&mut hdr).map_err(|e| e.to_string())?;
        let (version, nb, hsize, flags) = (rd32(&hdr, 0), rd32(&hdr, 4), rd32(&hdr, 8), rd32(&hdr, 12));
        if version != 0x20000 || hsize as usize != HEADER_SIZE || nb > 65536 {
            return Err(format!("{}: not a supported Gust PAK", path.display()));
        }
        let mut table = vec![0u8; nb as usize * ENTRY_SIZE];
        file.read_exact(&mut table).map_err(|e| e.to_string())?;
        let data_start = (HEADER_SIZE + table.len()) as u64;
        let mut entries = Vec::with_capacity(nb as usize);
        for i in 0..nb as usize {
            let e = &table[i * ENTRY_SIZE..(i + 1) * ENTRY_SIZE];
            let mut name = [0u8; 128];
            name.copy_from_slice(&e[..128]);
            let mut key = [0u8; 32];
            key.copy_from_slice(&e[132..164]);
            let encoded = flags & 0x10 != 0 || key.iter().any(|&b| b != 0);
            if encoded {
                for (k, m) in key.iter_mut().zip(MASTER_KEY_A27) {
                    *k ^= m;
                }
                xor(&mut name, &key);
            }
            let len = name.iter().position(|&c| c == 0).unwrap_or(128);
            let raw = &name[..len];
            if raw.iter().any(|&c| !(0x20..0x7f).contains(&c)) {
                return Err(format!("{}: entry {i} has an undecodable name (wrong key?)", path.display()));
            }
            let path = String::from_utf8_lossy(raw).replace('\\', "/").trim_start_matches('/').to_lowercase();
            entries.push(Entry { path, size: rd32(e, 128), key, offset: data_start + rd64(e, 168), encoded });
        }
        Ok(Pak { file, entries })
    }

    pub fn read(&mut self, idx: usize) -> Result<Vec<u8>> {
        let e = &self.entries[idx];
        let mut buf = vec![0u8; e.size as usize];
        self.file.seek(SeekFrom::Start(e.offset)).map_err(|x| x.to_string())?;
        self.file.read_exact(&mut buf).map_err(|x| format!("{}: {x}", e.path))?;
        if e.encoded {
            xor(&mut buf, &e.key);
        }
        Ok(buf)
    }
}
