use gust::{ebm, enc, g1t, glyph, pak::Pak};
use std::path::PathBuf;

fn game() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var("RYZA_GAME").unwrap_or_else(|_| {
        format!("{}/Games/Atelier Ryza - Secret Trilogy DX/Atelier Ryza 1 DX", std::env::var("HOME").unwrap())
    }));
    p.join("Atelier_Ryza_DX.exe").exists().then_some(p)
}
fn fr_src() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var("RYZA_FR_SRC").unwrap_or_else(|_| "/mnt/hdd/Téléchargements/A21R_patch_fr-FR-main".into()));
    p.join("ryzadx_table.yaml").exists().then_some(p)
}

#[test]
fn pak_and_e_roundtrip() {
    let Some(g) = game() else { return };
    let mut p = Pak::open(&g.join("Data/PACK02.PAK")).unwrap();
    let find = |p: &Pak, n: &str| p.entries.iter().position(|e| e.path == n).unwrap();
    let e = p.read(find(&p, "saves/text_en/strcombineall.xml.e")).unwrap();
    let plain = p.read(find(&p, "saves/text_en/strcombineall.xml")).unwrap();
    let dec = enc::decode(&e, &enc::A21).unwrap();
    assert_eq!(dec, plain, "decoded .e must equal the plain xml shipped next to it");
    let re = enc::encode(&plain, &enc::A21).unwrap();
    assert_eq!(enc::decode(&re, &enc::A21).unwrap(), plain);
    let all: Vec<usize> = (0..p.entries.len()).filter(|&i| p.entries[i].path.ends_with(".e")).collect();
    let mut fails = vec![];
    for &i in &all {
        if enc::decode(&p.read(i).unwrap(), &enc::A21).is_err() {
            fails.push(p.entries[i].path.clone());
        }
    }
    assert_eq!((all.len() - fails.len(), fails.len()), (391, 8), "{fails:?}");
}

#[test]
fn ebm_from_fr_json_matches_layout() {
    let (Some(g), Some(fr)) = (game(), fr_src()) else { return };
    let mut p = Pak::open(&g.join("Data/PACK01.PAK")).unwrap();
    let path = "event/event_en/qn08/event_message_qn08_010.ebm";
    let i = p.entries.iter().position(|e| e.path == path).unwrap();
    let en = ebm::strings(&p.read(i).unwrap()).unwrap();
    let json = std::fs::read_to_string(fr.join("event/event_en/qn08/event_message_qn08_010.json")).unwrap();
    let (name, bin) = ebm::from_json(&json).unwrap();
    assert_eq!(name, "event_message_qn08_010.ebm");
    let frs = ebm::strings(&bin).unwrap();
    assert_eq!(frs.len(), en.len());
    assert_eq!(frs[0], "Tiens, mais c’est Peter.");
}

#[test]
fn g1t_rebuild_with_fr_dds() {
    let (Some(g), Some(fr)) = (game(), fr_src()) else { return };
    let tpl = std::fs::read(g.join("Data/x64/Res_EN/ui/a21_title.g1t")).unwrap();
    let dds = std::fs::read(fr.join("Data/x64/Res_EN/ui/a21_title/000.dds")).unwrap();
    let out = g1t::rebuild(&tpl, &[(0, dds.clone())]).unwrap();
    assert_eq!(out.len(), tpl.len());
    assert_eq!(&out[out.len() - 64..], &g1t::dds_payload(&dds).unwrap()[g1t::dds_payload(&dds).unwrap().len() - 64..]);
    for f in walk(&g.join("Data/x64/Res_EN")) {
        if f.extension().is_some_and(|e| e == "g1t") {
            g1t::count(&std::fs::read(&f).unwrap()).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
        }
    }
}

#[test]
fn glyph_tables_from_yaml() {
    let (Some(g), Some(fr)) = (game(), fr_src()) else { return };
    let exe = std::fs::read(g.join("Atelier_Ryza_DX.exe")).unwrap();
    let tables = glyph::parse_yaml(&std::fs::read_to_string(fr.join("ryzadx_table.yaml")).unwrap()).unwrap();
    assert_eq!(tables.len(), 4);
    for t in &tables {
        assert_eq!(t.glyphs.len(), 26, "{}", t.name);
        let n = glyph::table_len(&exe[t.offset as usize..], t.count as usize);
        assert!(n == 1774 || (n == 1631 && t.name.contains("01_hd2160")), "{} -> {n}", t.name);
        let mut recs = exe[t.offset as usize..t.offset as usize + n * 28].to_vec();
        let before: Vec<u32> = recs.chunks(28).map(|c| u32::from_le_bytes(c[..4].try_into().unwrap())).collect();
        glyph::apply(&mut recs, &t.glyphs, &Default::default()).unwrap();
        let ids: Vec<u32> = recs.chunks(28).map(|c| u32::from_le_bytes(c[..4].try_into().unwrap())).collect();
        for id in before.iter().filter(|&&i| (0xD090..=0xD4BF).contains(&i)) {
            assert!(ids.contains(id), "icon {id:#x} lost in {}", t.name);
        }
        assert!(ids.windows(2).all(|w| w[0] < w[1]));
        for c in "éèàçœ«»".chars() {
            assert!(ids.contains(&glyph::utf8_id(c)), "{c} missing in {}", t.name);
        }
    }
}

fn walk(d: &std::path::Path) -> Vec<PathBuf> {
    let mut v = vec![];
    for e in std::fs::read_dir(d).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() { v.extend(walk(&p)) } else { v.push(p) }
    }
    v
}

#[test]
fn g1t_resized_texture() {
    let (Some(g), Some(fr)) = (game(), fr_src()) else { return };
    let tpl = std::fs::read(g.join("Data/x64/Res_EN/ui/neo/neo_a21_telop04.g1t")).unwrap();
    let dds = std::fs::read(fr.join("Data/x64/Res_EN/ui/neo/neo_a21_telop04/000.dds")).unwrap();
    let out = g1t::rebuild(&tpl, &[(0, dds.clone())]).unwrap();
    let p = g1t::dds_payload(&dds).unwrap();
    assert_eq!(out.len(), tpl.len() - 2400 * 2048 + p.len());
    assert_eq!(u32::from_le_bytes(out[8..12].try_into().unwrap()) as usize, out.len());
    assert_eq!(u32::from_le_bytes(out[0x2c + 12..0x2c + 16].try_into().unwrap()), 2600);
    assert_eq!(&out[out.len() - p.len()..], p);
    assert_eq!(g1t::count(&out).unwrap(), 1);
    assert_eq!(g1t::rebuild(&tpl, &[]).unwrap(), tpl);
}
