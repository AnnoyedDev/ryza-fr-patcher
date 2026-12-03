use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::Path;

const MAGIC: &[u8; 8] = b"RYZA1AFR";
const FORMAT: u16 = 1;
const SIGNED: u8 = 1;
const WINDOW_LOG: u32 = 27;
const LEVEL: i32 = 22;
const KEPT: [&str; 4] = ["json", "xml", "dds", "yaml"];

include!("../../../assets/team_public_key.rs");

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Header {
    pub nom: String,
    pub version: String,
    pub auteur: String,
    pub date: String,
}

impl Header {
    fn to_json(&self) -> Vec<u8> {
        let v = serde_json::json!({ "nom": self.nom, "version": self.version, "auteur": self.auteur, "date": self.date });
        serde_json::to_vec(&v).unwrap()
    }
    fn from_json(b: &[u8]) -> Result<Self, String> {
        let v: serde_json::Value = serde_json::from_slice(b).map_err(|e| format!("en-tête du .afr illisible : {e}"))?;
        let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_string();
        Ok(Header { nom: s("nom"), version: s("version"), auteur: s("auteur"), date: s("date") })
    }
    pub fn line(&self) -> String {
        format!("{} {} ({}, {})", self.nom, self.version, self.auteur, self.date)
    }
}

pub fn collect(dir: &Path) -> Result<BTreeMap<String, Vec<u8>>, String> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) -> Result<(), String> {
        for e in std::fs::read_dir(dir).map_err(|e| format!("{} : {e}", dir.display()))? {
            let p = e.map_err(|e| e.to_string())?.path();
            if p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')) {
                continue;
            }
            if p.is_dir() {
                walk(root, &p, out)?;
            } else if p.extension().is_some_and(|x| KEPT.iter().any(|k| x.eq_ignore_ascii_case(k))) {
                let rel = p.strip_prefix(root).unwrap().components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
                out.insert(rel, std::fs::read(&p).map_err(|e| format!("{} : {e}", p.display()))?);
            }
        }
        Ok(())
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out)?;
    if out.is_empty() {
        return Err(format!("aucun fichier de traduction dans {}", dir.display()));
    }
    Ok(out)
}

fn payload(files: &BTreeMap<String, Vec<u8>>) -> Vec<u8> {
    let mut out = Vec::with_capacity(files.values().map(Vec::len).sum::<usize>() + files.len() * 64);
    out.extend((files.len() as u32).to_le_bytes());
    for (path, data) in files {
        out.extend((path.len() as u16).to_le_bytes());
        out.extend(path.as_bytes());
        out.extend((data.len() as u64).to_le_bytes());
    }
    for data in files.values() {
        out.extend(data);
    }
    out
}

fn unpayload(raw: &[u8]) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let bad = || "contenu du .afr incohérent".to_owned();
    let mut at = 0usize;
    let mut take = |n: usize| -> Result<&[u8], String> {
        let s = raw.get(at..at.checked_add(n).ok_or_else(bad)?).ok_or_else(bad)?;
        at += n;
        Ok(s)
    };
    let count = u32::from_le_bytes(take(4)?.try_into().unwrap()) as usize;
    let mut table = Vec::with_capacity(count.min(1 << 16));
    for _ in 0..count {
        let len = u16::from_le_bytes(take(2)?.try_into().unwrap()) as usize;
        let path = String::from_utf8(take(len)?.to_vec()).map_err(|_| bad())?;
        if path.starts_with('/') || path.contains('\\') || path.contains(':') || path.split('/').any(|p| p == ".." || p.is_empty()) {
            return Err(format!("chemin refusé dans le .afr : {path}"));
        }
        table.push((path, u64::from_le_bytes(take(8)?.try_into().unwrap()) as usize));
    }
    let mut files = BTreeMap::new();
    for (path, size) in table {
        files.insert(path, take(size)?.to_vec());
    }
    Ok(files)
}

pub fn encode(header: &Header, files: &BTreeMap<String, Vec<u8>>, key: &SigningKey) -> Result<Vec<u8>, String> {
    let e = |e: std::io::Error| e.to_string();
    let mut enc = zstd::stream::Encoder::new(Vec::new(), LEVEL).map_err(e)?;
    enc.include_checksum(true).map_err(e)?;
    enc.long_distance_matching(true).map_err(e)?;
    enc.window_log(WINDOW_LOG).map_err(e)?;
    enc.multithread(std::thread::available_parallelism().map_or(1, |n| n.get() as u32)).map_err(e)?;
    enc.write_all(&payload(files)).map_err(e)?;
    let body = enc.finish().map_err(e)?;

    let header_json = header.to_json();
    let mut out = Vec::with_capacity(body.len() + header_json.len() + 128);
    out.extend(MAGIC);
    out.extend(FORMAT.to_le_bytes());
    out.push(SIGNED);
    out.push(0);
    out.extend((header_json.len() as u32).to_le_bytes());
    out.extend(&header_json);
    out.extend(&body);
    out.extend(key.sign(blake3::hash(&out).as_bytes()).to_bytes());
    let hash = blake3::hash(&out);
    out.extend(hash.as_bytes());
    Ok(out)
}

fn check<'a>(bytes: &'a [u8], public: &[u8; 32]) -> Result<(Header, &'a [u8]), String> {
    if bytes.len() < 16 + 64 + 32 || &bytes[..8] != MAGIC {
        return Err("ce fichier n'est pas un pack de traduction .afr".into());
    }
    let (content, hash) = bytes.split_at(bytes.len() - 32);
    if blake3::hash(content).as_bytes() != hash {
        return Err("le .afr est abîmé (contrôle d'intégrité en échec) : retéléchargez-le".into());
    }
    let format = u16::from_le_bytes([bytes[8], bytes[9]]);
    if format > FORMAT {
        return Err(format!("ce .afr utilise le format {format}, plus récent que ce patcheur : téléchargez la dernière version"));
    }
    if bytes[10] & SIGNED == 0 {
        return Err("ce .afr n'est pas signé : ce n'est pas un pack officiel".into());
    }
    let header_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let header = Header::from_json(content.get(16..16 + header_len).ok_or("en-tête du .afr tronqué")?)?;
    let (signed, signature) = content.split_at(content.len() - 64);
    let signature = Signature::from_slice(signature).map_err(|_| "signature illisible")?;
    let key = VerifyingKey::from_bytes(public).map_err(|e| e.to_string())?;
    if key.verify(blake3::hash(signed).as_bytes(), &signature).is_err() {
        return Err("signature invalide : ce .afr n'a pas été publié par l'équipe de traduction".into());
    }
    Ok((header, signed.get(16 + header_len..).ok_or("charge du .afr tronquée")?))
}

pub fn peek(path: &Path) -> Result<Header, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{} : {e}", path.display()))?;
    check(&bytes, &TEAM_PUBLIC_KEY).map(|(h, _)| h)
}

pub fn decode_with(bytes: &[u8], public: &[u8; 32]) -> Result<(Header, BTreeMap<String, Vec<u8>>), String> {
    let (header, body) = check(bytes, public)?;
    let mut dec = zstd::stream::Decoder::new(body).map_err(|e| e.to_string())?;
    dec.window_log_max(WINDOW_LOG).map_err(|e| e.to_string())?;
    let mut raw = Vec::new();
    dec.read_to_end(&mut raw).map_err(|e| format!("décompression du .afr : {e}"))?;
    Ok((header, unpayload(&raw)?))
}

pub fn extract(path: &Path, dir: &Path) -> Result<Header, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{} : {e}", path.display()))?;
    let (header, files) = decode_with(&bytes, &TEAM_PUBLIC_KEY)?;
    for (rel, data) in &files {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).map_err(|e| e.to_string())?;
        std::fs::write(&p, data).map_err(|e| format!("{} : {e}", p.display()))?;
    }
    Ok(header)
}

pub fn load_key(path: &Path) -> Result<SigningKey, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("clé de l'équipe {} : {e}", path.display()))?;
    let hex = text.trim();
    let bytes: Vec<u8> = (0..hex.len()).step_by(2).filter_map(|i| hex.get(i..i + 2).and_then(|h| u8::from_str_radix(h, 16).ok())).collect();
    let seed: [u8; 32] = bytes.try_into().map_err(|_| format!("{} n'est pas une clé valide", path.display()))?;
    Ok(SigningKey::from_bytes(&seed))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> (Header, BTreeMap<String, Vec<u8>>) {
        let h = Header { nom: "Patch FR".into(), version: "2.01".into(), auteur: "DOCT".into(), date: "2026-12-03".into() };
        let files = BTreeMap::from([("saves/text_en/a.xml".to_string(), b"<x>Bonjour</x>".repeat(50)), ("b.dds".to_string(), vec![7; 4096])]);
        (h, files)
    }

    #[test]
    fn roundtrip_and_refusals() {
        let key = SigningKey::from_bytes(&[3; 32]);
        let public = key.verifying_key().to_bytes();
        let (h, files) = sample();
        let bytes = encode(&h, &files, &key).unwrap();
        assert_eq!(decode_with(&bytes, &public).unwrap(), (h, files));
        let other = SigningKey::from_bytes(&[4; 32]).verifying_key().to_bytes();
        assert!(decode_with(&bytes, &other).unwrap_err().contains("signature invalide"));
        let mut bad = bytes.clone();
        bad[40] ^= 1;
        assert!(decode_with(&bad, &public).unwrap_err().contains("abîmé"));
    }

    #[test]
    fn paths_cannot_escape() {
        let files = BTreeMap::from([("../evil.dll".to_string(), vec![1])]);
        assert!(unpayload(&payload(&files)).unwrap_err().contains("chemin refusé"));
    }
}
