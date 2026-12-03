pub mod ebm;
pub mod enc;
pub mod g1t;
pub mod glyph;
pub mod hexjson;
pub mod pak;

pub type Result<T> = std::result::Result<T, String>;

pub(crate) fn rd32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
pub(crate) fn rd64(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}
