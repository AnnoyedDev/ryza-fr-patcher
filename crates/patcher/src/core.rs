use gust::{ebm, enc, g1t, glyph, hexjson, pak::Pak};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

pub type Result<T> = std::result::Result<T, String>;

pub const EXE: &str = "Atelier_Ryza_DX.exe";
pub const EXE_SHA256: &str = "5d6f153a17832ea20926ae2c4d846182c454d192863d8cf353fad0d070d3a8f6";
pub const DLL_NAME: &str = "RYZAFR.dll";
const DATA_DIR: &str = "ryzafr";
const PAK_ORDER: [&str; 11] = [
    "PACK03.PAK", "PACK00_01.PAK", "PACK00_02.PAK", "PACK00_03.PAK", "PACK00_04_01.PAK", "PACK00_04_02.PAK",
    "PACK00_04_03.PAK", "PACK00_04_04.PAK", "PACK00_04_05.PAK", "PACK01.PAK", "PACK02.PAK",
];

#[derive(Clone, Debug)]
pub struct Options {
    pub french_default: bool,
    pub fsr: bool,
    pub fsr_sharpness: f32,
    pub ultra: bool,
    pub translation: String,
}

impl Default for Options {
    fn default() -> Self {
        Options { french_default: true, fsr: false, fsr_sharpness: 0.2, ultra: false, translation: String::new() }
    }
}

#[derive(Debug, PartialEq)]
pub enum Status {
    NoGame,
    Clean,
    Patched,
    UnknownExe(String),
}

struct Out {
    res: PathBuf,
    event: PathBuf,
    text: PathBuf,
    ui: PathBuf,
    data: PathBuf,
    gfx: PathBuf,
    qmenu: PathBuf,
}

fn out_dirs(game: &Path) -> Out {
    Out {
        res: game.join("Data/x64/Res_FR"),
        event: game.join("Event/event_FR"),
        text: game.join("Saves/Text_FR"),
        ui: game.join("Saves/ui_FR"),
        data: game.join(DATA_DIR),
        gfx: game.join("Saves/GraphicsUltraFR"),
        qmenu: game.join("Saves/QuickMeFR"),
    }
}

pub fn sha256(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

fn err<E: std::fmt::Display>(ctx: &Path) -> impl Fn(E) -> String + '_ {
    move |e| format!("{}: {e}", ctx.display())
}

fn write_atomic(path: &Path, data: &[u8]) -> Result<()> {
    let tmp = path.with_extension("ryzafr-tmp");
    fs::write(&tmp, data).map_err(err(&tmp))?;
    fs::rename(&tmp, path).map_err(err(path))
}

fn write_new(path: &Path, data: &[u8]) -> Result<()> {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p).map_err(err(p))?;
    }
    let _ = fs::remove_file(path);
    fs::write(path, data).map_err(err(path))
}

fn link_or_copy(src: &Path, dst: &Path) -> Result<()> {
    if let Some(p) = dst.parent() {
        fs::create_dir_all(p).map_err(err(p))?;
    }
    let _ = fs::remove_file(dst);
    if fs::hard_link(src, dst).is_err() {
        fs::copy(src, dst).map_err(err(src))?;
    }
    Ok(())
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    for e in fs::read_dir(dir).map_err(err(dir))? {
        let p = e.map_err(err(dir))?.path();
        if p.is_dir() {
            walk(&p, out)?;
        } else {
            out.push(p);
        }
    }
    Ok(())
}

fn find_ci(root: &Path, rel: &str) -> Option<PathBuf> {
    let mut cur = root.to_path_buf();
    for part in rel.split('/') {
        let next = fs::read_dir(&cur).ok()?.flatten().map(|e| e.path()).find(|p| {
            p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(part))
        })?;
        cur = next;
    }
    Some(cur)
}

fn pe_import_name_offset(exe: &[u8], dll: &str) -> Result<(usize, usize)> {
    let rd16 = |o: usize| u16::from_le_bytes([exe[o], exe[o + 1]]) as usize;
    let rd32 = |o: usize| u32::from_le_bytes(exe[o..o + 4].try_into().unwrap()) as usize;
    if exe.len() < 0x400 || &exe[..2] != b"MZ" {
        return Err("not a PE file".into());
    }
    let nt = rd32(0x3c);
    let nsec = rd16(nt + 6);
    let opt = nt + 24;
    let sec = opt + rd16(nt + 20);
    let imp_rva = rd32(opt + 112 + 8);
    let to_off = |rva: usize| -> Option<usize> {
        (0..nsec).map(|i| sec + i * 40).find_map(|s| {
            let (va, vs, raw) = (rd32(s + 12), rd32(s + 8).max(rd32(s + 16)), rd32(s + 20));
            (va..va + vs).contains(&rva).then(|| rva - va + raw)
        })
    };
    let mut d = to_off(imp_rva).ok_or("import table not found")?;
    while rd32(d + 12) != 0 {
        let off = to_off(rd32(d + 12)).ok_or("bad import name")?;
        let end = exe[off..].iter().position(|&c| c == 0).ok_or("bad import name")?;
        if exe[off..off + end].eq_ignore_ascii_case(dll.as_bytes()) {
            return Ok((off, end));
        }
        d += 20;
    }
    Err(format!("import {dll} not found"))
}

pub fn rename_import(exe: &[u8], from: &str, to: &str) -> Result<Vec<u8>> {
    let (off, len) = pe_import_name_offset(exe, from)?;
    let room = len + exe[off + len..].iter().take_while(|&&c| c == 0).count() - 1;
    if to.len() > room {
        return Err("new import name is too long".into());
    }
    let mut out = exe.to_vec();
    out[off..off + len.max(to.len())].fill(0);
    out[off..off + to.len()].copy_from_slice(to.as_bytes());
    Ok(out)
}

pub fn status(game: &Path) -> Status {
    let Ok(exe) = fs::read(game.join(EXE)) else { return Status::NoGame };
    if pe_import_name_offset(&exe, DLL_NAME).is_ok() {
        return Status::Patched;
    }
    match sha256(&exe) {
        s if s == EXE_SHA256 => Status::Clean,
        s => Status::UnknownExe(s),
    }
}

fn str_elements(xml: &str) -> Vec<(u32, std::ops::Range<usize>)> {
    let mut v = vec![];
    let mut i = 0;
    while let Some(p) = xml[i..].find("<str ") {
        let s = i + p;
        let Some(e) = xml[s..].find("/>").map(|e| s + e + 2) else { break };
        let el = &xml[s..e];
        if let Some(n) = el.find("String_No=\"").and_then(|k| {
            let r = &el[k + 11..];
            r[..r.find('"')?].parse().ok()
        }) {
            v.push((n, s..e));
        }
        i = e;
    }
    v
}

pub fn merge_strings(en: &str, fr: &[String]) -> String {
    let mut map = std::collections::HashMap::new();
    let mut order = vec![];
    for doc in fr {
        for (n, r) in str_elements(doc) {
            if map.insert(n, doc[r].to_string()).is_none() {
                order.push(n);
            }
        }
    }
    let elems = str_elements(en);
    let known: HashSet<u32> = elems.iter().map(|(n, _)| *n).collect();
    let tail_start = elems.last().map_or(0, |(_, r)| r.end);
    let close = tail_start + en[tail_start..].rfind("</Root>").unwrap_or(en.len() - tail_start);
    let mut before: std::collections::BTreeMap<usize, Vec<u32>> = Default::default();
    let mut after: std::collections::BTreeMap<usize, Vec<u32>> = Default::default();
    let mut at_end = vec![];
    let mut new: Vec<u32> = order.into_iter().filter(|n| !known.contains(n)).collect();
    new.sort_unstable();
    for n in new {
        let cat = n >> 16;
        if let Some((_, r)) = elems.iter().find(|(m, _)| m >> 16 == cat && *m > n) {
            before.entry(r.start).or_default().push(n);
        } else if let Some((_, r)) = elems.iter().rev().find(|(m, _)| m >> 16 == cat) {
            after.entry(r.end).or_default().push(n);
        } else {
            at_end.push(n);
        }
    }
    let mut out = String::with_capacity(en.len() + en.len() / 4);
    let mut last = 0;
    for (n, r) in &elems {
        out.push_str(&en[last..r.start]);
        for m in before.get(&r.start).into_iter().flatten() {
            out.push_str(&format!("{}\n\t", map[m]));
        }
        out.push_str(map.get(n).map_or(&en[r.clone()], |s| s.as_str()));
        for m in after.get(&r.end).into_iter().flatten() {
            out.push_str(&format!("\n\t{}", map[m]));
        }
        last = r.end;
    }
    out.push_str(&en[last..close]);
    for n in at_end {
        out.push_str(&format!("\t{}\n", map[&n]));
    }
    out.push_str(&en[close..]);
    out
}

type Attrs = &'static [(&'static str, &'static str)];
const LEVELS: &[(&str, &str, Attrs, Attrs)] = &[
    ("shadowpreset.xml", "High",
        &[("Width_1st", "8192"), ("Height_1st", "8192"), ("Width_2nd", "8192"), ("Height_2nd", "8192"), ("Width_3rd", "8192"), ("Height_3rd", "8192")],
        &[("Width_1st", "16384"), ("Height_1st", "16384"), ("Width_2nd", "8192"), ("Height_2nd", "8192"), ("Width_3rd", "8192"), ("Height_3rd", "8192")]),
    ("shadowdistpreset.xml", "High", &[("Distance", "1.5")], &[("Distance", "2.5")]),
    ("disprangepreset.xml", "High",
        &[("ObjFar", "80000"), ("ObjMiddle", "40000"), ("ObjNear", "16000"), ("Chara", "20000"), ("Enemy", "20000"), ("PhantomNpc", "20000"), ("PhantomEnemy", "20000"), ("Gimmick", "20000"), ("Effect", "20000"), ("EffectGimmick", "20000")],
        &[("ObjFar", "160000"), ("ObjMiddle", "80000"), ("ObjNear", "32000"), ("Chara", "40000"), ("Enemy", "40000"), ("PhantomNpc", "40000"), ("PhantomEnemy", "40000"), ("Gimmick", "40000"), ("Effect", "40000"), ("EffectGimmick", "40000")]),
    ("loddistpreset.xml", "High", &[("Lod_hi_dist", "20000"), ("Lod_mid_dist", "60000")], &[("Lod_hi_dist", "40000"), ("Lod_mid_dist", "120000")]),
    ("rlrpreset.xml", "High", &[("MaxRaySamples", "512")], &[("MaxRaySamples", "1024")]),
    ("grassrangepreset.xml", "Middle", &[("FarClipBegin", "16000"), ("FarClipEnd", "30000")], &[("FarClipBegin", "32000"), ("FarClipEnd", "60000")]),
    ("grassqualitypreset.xml", "Middle", &[("Density", "1.5")], &[("Density", "2")]),
    ("pointlightpreset.xml", "Middle", &[("ClusterFarLimitZ", "200000"), ("LightFadeOutRange", "4000")], &[("ClusterFarLimitZ", "400000"), ("LightFadeOutRange", "8000")]),
    ("effectpreset.xml", "High", &[], &[]),
    ("texturepreset.xml", "High", &[], &[]),
    ("waterqualitypreset.xml", "High", &[], &[]),
    ("generalpreset.xml", "High", GENERAL_ULTRA, GENERAL_MAX),
];
const GENERAL_ULTRA: Attrs = &[
    ("DispRangeType", "Ultra"), ("EffectType", "Ultra"), ("GrassRangeType", "Ultra"), ("GrassQualityType", "Ultra"), ("PointLightType", "Ultra"), ("RLRType", "Ultra"),
    ("ShadowType", "Ultra"), ("TextureType", "Ultra"), ("ShadowDistType", "Ultra"), ("WaterQuality", "Ultra"), ("LODDistType", "Ultra"),
];
const GENERAL_MAX: Attrs = &[
    ("DispRangeType", "Max"), ("EffectType", "Max"), ("GrassRangeType", "Max"), ("GrassQualityType", "Max"), ("PointLightType", "Max"), ("RLRType", "Max"),
    ("ShadowType", "Max"), ("TextureType", "Max"), ("ShadowDistType", "Max"), ("WaterQuality", "Max"), ("LODDistType", "Max"),
];

fn set_attrs(line: &str, attrs: &[(&str, &str)]) -> String {
    let mut l = line.to_string();
    for (k, v) in attrs {
        let key = format!(" {k}=\"");
        if let Some(i) = l.find(&key) {
            let start = i + key.len();
            let end = start + l[start..].find('"').unwrap_or(0);
            l.replace_range(start..end, v);
        }
    }
    l
}

fn ultra_preset(pak_path: &str, xml: &[u8]) -> Vec<u8> {
    let name = pak_path.rsplit('/').next().unwrap_or_default();
    let Some((_, base, ultra, max)) = LEVELS.iter().find(|(f, ..)| *f == name) else { return xml.to_vec() };
    let text = String::from_utf8_lossy(xml).into_owned();
    let row_key = format!("Field=\"Default\" Type=\"{base}\"");
    let mut out = vec![];
    for line in text.split('\n') {
        out.push(line.to_string());
        if line.contains(&row_key) {
            for (level, attrs) in [("Ultra", ultra), ("Max", max)] {
                let row = line.replace(&format!("Type=\"{base}\""), &format!("Type=\"{level}\""));
                out.push(set_attrs(&row, attrs));
            }
        }
    }
    out.join("\n").into_bytes()
}

pub const GRAPHICS_240: &str = "« 240 IPS » dans « Taux de rafraîchissement max. », entre 144 IPS et Illimité (menu en français).";
pub const GRAPHICS_ULTRA: &str = "les qualités proposent « Ultra » et « Maximum » à la place de « Faible » et « Moyenne ». \
Une option réglée sur « Élevée » passe sur « Maximum » : baissez-la si le jeu ralentit.";

const PATCH_STRINGS: &str = "<Root>\n\t<str String_No=\"655648\" Text=\"240 IPS\"/>\n\t<str String_No=\"655649\" Text=\"Ultra\"/>\n\t<str String_No=\"655650\" Text=\"Maximum\"/>\n</Root>\n";

fn graphics_menu(xml: &[u8], ultra: bool) -> Vec<u8> {
    const QUALITY: [&str; 9] = ["QUALITY_ALL", "QUALITY_TEX", "QUALITY_SHADOW", "QUALITY_RLR", "QUALITY_EFF", "SHADOW_DRAW_DIST", "WATER_QUALITY", "LOD_DIST", "GRASS_DENSITY"];
    const DISTANCE: [&str; 3] = ["DISPRANGE", "POINTLIGHT", "GRASS_RANGE"];
    let d = |n: u32| format!("STR_QUICK_MENU_DEFINE_{n:03}");
    let text = String::from_utf8_lossy(xml).into_owned();
    let lines: Vec<String> = text
        .split('\n')
        .map(|line| {
            let key = line.split("key=\"GRAPHICS_").nth(1).and_then(|r| r.split('"').next()).unwrap_or("");
            if key == "FRAME_RATE_LIMIT" {
                return line.replace(" select5=\"STR_QUICK_MENU_DEFINE_286\"", &format!(" select5=\"{}\" select6=\"{}\"", d(287), d(286)));
            }
            let top = if QUALITY.contains(&key) { 30 } else if DISTANCE.contains(&key) { 43 } else { return line.to_string() };
            if !ultra {
                return line.to_string();
            }
            set_attrs(line, &[("default_value", "0"), ("select1", &d(top)), ("select2", &d(288)), ("select3", &d(289))])
        })
        .collect();
    lines.join("\n").into_bytes()
}

pub fn install_from(game: &Path, source: &Path, opts: &Options, dll: &[u8], log: &mut dyn FnMut(String)) -> Result<()> {
    if source.is_dir() {
        return install(game, source, opts, dll, log);
    }
    log("Vérification de la signature et décompression du pack…".into());
    let tmp = std::env::temp_dir().join(format!("ryzafr-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let r = crate::afr::extract(source, &tmp).and_then(|h| {
        log(format!("Traduction : {} (pack officiel)", h.line()));
        install(game, &tmp, &Options { translation: h.version.clone(), ..opts.clone() }, dll, log)
    });
    let _ = fs::remove_dir_all(&tmp);
    r
}

pub fn install(game: &Path, source: &Path, opts: &Options, dll: &[u8], log: &mut dyn FnMut(String)) -> Result<()> {
    match status(game) {
        Status::NoGame => return Err(format!("{EXE} introuvable dans {}", game.display())),
        Status::UnknownExe(s) => {
            return Err(format!("version de {EXE} non prise en charge (sha256 {s}). Le patch vise la version Steam 1.0.0.2."))
        }
        Status::Patched => {
            log("Patch déjà installé : remise à zéro avant mise à jour…".into());
            uninstall(game, log)?;
        }
        Status::Clean => {}
    }
    let r = install_inner(game, source, opts, dll, log);
    if r.is_err() {
        log("Erreur : nettoyage des fichiers partiellement installés…".into());
        let _ = remove_outputs(game);
        let _ = fs::remove_dir_all(game.join(DATA_DIR));
    }
    r
}

fn install_inner(game: &Path, source: &Path, opts: &Options, dll: &[u8], log: &mut dyn FnMut(String)) -> Result<()> {
    let o = out_dirs(game);
    let exe = fs::read(game.join(EXE)).map_err(err(&game.join(EXE)))?;
    let src_res = find_ci(source, "Data/x64/Res_EN");
    let src_event = find_ci(source, "event/event_en");
    let src_text = find_ci(source, "saves/text_en");
    let src_ui_en = find_ci(source, "saves/ui_en");
    let src_ui_cmn = find_ci(source, "saves/ui_cmn");
    let yaml = find_ci(source, "ryzadx_table.yaml");
    if [&src_res, &src_event, &src_text, &src_ui_en, &src_ui_cmn].iter().all(|x| x.is_none()) {
        return Err(format!(
            "{} ne ressemble pas à un dossier de traduction (attendu : Data/x64/Res_EN, event/event_en, saves/text_en, saves/ui_en…)",
            source.display()
        ));
    }
    for d in [&o.res, &o.event, &o.text, &o.ui, &o.gfx, &o.qmenu] {
        if d.exists() {
            fs::remove_dir_all(d).map_err(err(d))?;
        }
    }
    fs::create_dir_all(o.data.join("backup")).map_err(err(&o.data))?;
    let mut created = vec![];
    for p in ["Event", "Saves"] {
        if !game.join(p).exists() {
            created.push(p.to_string());
        }
    }

    log("Copie de la base anglaise (Res_EN)…".into());
    let res_en = game.join("Data/x64/Res_EN");
    let mut files = vec![];
    walk(&res_en, &mut files)?;
    for f in &files {
        link_or_copy(f, &o.res.join(f.strip_prefix(&res_en).unwrap()))?;
    }
    log("Extraction des textes anglais depuis les PAK…".into());
    let mut done = HashSet::new();
    let mut en_combined: Option<Vec<u8>> = None;
    for name in PAK_ORDER {
        let path = game.join("Data").join(name);
        if !path.exists() {
            continue;
        }
        let mut pak = Pak::open(&path)?;
        for i in 0..pak.entries.len() {
            let p = pak.entries[i].path.clone();
            let dst = if let Some(r) = p.strip_prefix("event/event_en/") {
                o.event.join(r)
            } else if let Some(r) = p.strip_prefix("saves/text_en/") {
                o.text.join(r)
            } else if let Some(r) = p.strip_prefix("saves/ui_en/") {
                o.ui.join(r)
            } else if let Some(r) = p.strip_prefix("saves/graphicssetting/").filter(|r| opts.ultra && r.ends_with(".xml")) {
                o.gfx.join(r)
            } else if p == "saves/quickmenu/graphicsmenu.xml" {
                o.qmenu.join("graphicsmenu.xml")
            } else {
                continue;
            };
            if !done.insert(p.clone()) {
                continue;
            }
            let data = pak.read(i)?;
            if p == "saves/text_en/strcombineall.xml" {
                en_combined = Some(data.clone());
            }
            if dst.starts_with(&o.qmenu) {
                let xml = graphics_menu(&data, opts.ultra);
                write_new(&dst.with_extension("xml.e"), &gust::enc::encode(&xml, &gust::enc::A21)?)?;
                continue;
            }
            if dst.starts_with(&o.gfx) {
                let xml = ultra_preset(&p, &data);
                write_new(&dst.with_extension("xml.e"), &gust::enc::encode(&xml, &gust::enc::A21)?)?;
                continue;
            }
            write_new(&dst, &data)?;
        }
    }
    let en_combined = en_combined.ok_or("saves/text_en/strcombineall.xml introuvable dans les PAK du jeu")?;

    let mut count = 0usize;
    if let Some(src) = &src_res {
        log("Textures : reconstruction des .g1t depuis les DDS…".into());
        let mut files = vec![];
        walk(src, &mut files)?;
        let g1t_dirs: HashSet<PathBuf> =
            files.iter().filter(|f| f.file_name().is_some_and(|n| n == "g1t.json")).map(|f| f.parent().unwrap().to_path_buf()).collect();
        for dir in &g1t_dirs {
            let jpath = dir.join("g1t.json");
            let j = hexjson::parse(&fs::read_to_string(&jpath).map_err(err(&jpath))?).map_err(err(&jpath))?;
            let name = j["name"].as_str().ok_or_else(|| format!("{}: champ \"name\" manquant", jpath.display()))?;
            let rel_parent = dir.parent().unwrap().strip_prefix(src).unwrap();
            let tpl_path = [res_en.join(rel_parent).join(name), game.join("Data/x64/Res_CMN").join(rel_parent).join(name)]
                .into_iter()
                .find(|p| p.exists())
                .ok_or_else(|| format!("texture d'origine introuvable : Res_EN ou Res_CMN/{}/{name}", rel_parent.display()))?;
            let tpl = fs::read(&tpl_path).map_err(err(&tpl_path))?;
            let mut dds = vec![];
            for (i, t) in j["textures"].as_array().map(|a| a.as_slice()).unwrap_or(&[]).iter().enumerate() {
                let f = dir.join(t["name"].as_str().unwrap_or_default());
                if f.exists() {
                    dds.push((i, fs::read(&f).map_err(err(&f))?));
                }
            }
            let out = g1t::rebuild(&tpl, &dds).map_err(|e| format!("{} : {e}", dir.display()))?;
            write_new(&o.res.join(rel_parent).join(name), &out)?;
            count += 1;
        }
        for f in files.iter().filter(|f| !g1t_dirs.iter().any(|d| f.starts_with(d))) {
            link_or_copy(f, &o.res.join(f.strip_prefix(src).unwrap()))?;
            count += 1;
        }
    }
    if let Some(src) = &src_event {
        log("Dialogues : conversion JSON → .ebm…".into());
        let mut files = vec![];
        walk(src, &mut files)?;
        for f in files {
            let rel_dir = f.parent().unwrap().strip_prefix(src).unwrap().to_path_buf();
            match f.extension().map(|e| e.to_string_lossy().to_lowercase()).as_deref() {
                Some("json") => {
                    let (name, data) = ebm::from_json(&fs::read_to_string(&f).map_err(err(&f))?).map_err(err(&f))?;
                    write_new(&o.event.join(&rel_dir).join(name.to_lowercase()), &data)?;
                }
                Some("ebm") => link_or_copy(&f, &o.event.join(&rel_dir).join(f.file_name().unwrap()))?,
                _ => continue,
            }
            count += 1;
        }
    }
    {
        log("Textes : fusion et chiffrement de strCombineAll.xml.e…".into());
        let mut fr_docs = vec![];
        if let Some(src) = &src_text {
            let combined = find_ci(src, "strcombineall.xml");
            let mut files = vec![];
            walk(src, &mut files)?;
            for f in files.iter().filter(|f| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("xml"))) {
                link_or_copy(f, &o.text.join(f.strip_prefix(src).unwrap()))?;
            }
            match combined {
                Some(c) => fr_docs.push(fs::read_to_string(&c).map_err(err(&c))?),
                None => {
                    for f in files.iter().filter(|f| f.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().starts_with("str_"))) {
                        fr_docs.push(fs::read_to_string(f).map_err(err(f))?);
                    }
                }
            }
        }
        let en = String::from_utf8_lossy(&en_combined).into_owned();
        fr_docs.push(PATCH_STRINGS.to_string());
        let merged = merge_strings(&en, &fr_docs);
        write_new(&o.text.join("strcombineall.xml"), merged.as_bytes())?;
        write_new(&o.text.join("strcombineall.xml.e"), &enc::encode(merged.as_bytes(), &enc::A21)?)?;
        count += fr_docs.len();
    }
    log("Interface : copie des mises en page…".into());
    for (src, is_cmn) in [(&src_ui_cmn, true), (&src_ui_en, false)] {
        let Some(src) = src else { continue };
        let mut files = vec![];
        walk(src, &mut files)?;
        for f in files.iter().filter(|f| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("xml"))) {
            let dst = o.ui.join(f.strip_prefix(src).unwrap());
            if is_cmn && dst.exists() {
                continue;
            }
            link_or_copy(f, &dst)?;
            count += 1;
        }
    }
    log(format!("{count} fichiers français intégrés."));

    if let Some(y) = &yaml {
        let tables = glyph::parse_yaml(&fs::read_to_string(y).map_err(err(y))?)?;
        let mut used = HashSet::new();
        let mut texts = vec![];
        walk(&o.text, &mut texts)?;
        for f in texts.iter().filter(|f| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("xml"))) {
            used.extend(fs::read_to_string(f).unwrap_or_default().chars().map(glyph::utf8_id));
        }
        let mut out = vec![];
        for t in &tables {
            let start = t.offset as usize;
            let n = glyph::table_len(exe.get(start..).ok_or("OffsetFromExe hors de l'exécutable")?, t.count as usize);
            let mut recs = exe[start..start + n * 28].to_vec();
            glyph::apply(&mut recs, &t.glyphs, &used).map_err(|e| format!("{} : {e}", t.name))?;
            out.push((t.offset, recs));
            log(format!("Police {} : {} glyphes ajoutés ({n} entrées).", t.name, t.glyphs.len()));
        }
        write_new(&o.data.join("glyphs.bin"), &glyph::serialize(&out))?;
    } else {
        log("Pas de ryzadx_table.yaml : les polices gardent leurs glyphes d'origine.".into());
    }
    if let (Some(t), Some(sig)) = (find_ci(source, "splash.txt"), find_ci(source, "splash.sig")) {
        write_new(&o.data.join("splash.txt"), &fs::read(&t).map_err(err(&t))?)?;
        write_new(&o.data.join("splash.sig"), &fs::read(&sig).map_err(err(&sig))?)?;
    }
    let ini = format!(
        "; Patch FR Atelier Ryza 1 DX - modifiable aussi en jeu avec F10\r\nlanguage={}\r\nultra={}\r\nfsr={}\r\nfsr_sharpness={:.1}\r\n",
        if opts.french_default { "fr" } else { "en" },
        opts.ultra as u8,
        opts.fsr as u8,
        opts.fsr_sharpness
    );
    write_new(&o.data.join("ryzafr.ini"), ini.as_bytes())?;
    let manifest = format!(
        "version={}\r\ntranslation={}\r\nexe_sha256={EXE_SHA256}\r\n{}",
        env!("CARGO_PKG_VERSION"),
        opts.translation,
        created.iter().map(|c| format!("created_dir={c}\r\n")).collect::<String>()
    );
    write_new(&o.data.join("manifest.txt"), manifest.as_bytes())?;

    write_new(&o.data.join("backup").join(EXE), &exe)?;
    write_new(&game.join(DLL_NAME), dll)?;
    let patched = rename_import(&exe, "VERSION.dll", DLL_NAME)?;
    write_atomic(&game.join(EXE), &patched)?;
    log("Exécutable patché (import VERSION.dll → RYZAFR.dll).".into());
    log(format!("Nouveau dans Paramètres > Graphismes : {GRAPHICS_240}"));
    if opts.ultra {
        log(format!("Nouveau dans Paramètres > Graphismes : {GRAPHICS_ULTRA}"));
    }
    Ok(())
}

fn remove_outputs(game: &Path) -> Result<()> {
    let o = out_dirs(game);
    for d in [&o.res, &o.event, &o.text, &o.ui, &o.gfx, &o.qmenu] {
        if d.exists() {
            fs::remove_dir_all(d).map_err(err(d))?;
        }
    }
    let _ = fs::remove_file(game.join(DLL_NAME));
    let manifest = fs::read_to_string(o.data.join("manifest.txt")).unwrap_or_default();
    for p in manifest.lines().filter_map(|l| l.strip_prefix("created_dir=")).chain(["Event", "Saves"]) {
        let d = game.join(p.trim());
        if d.is_dir() && fs::read_dir(&d).is_ok_and(|mut r| r.next().is_none()) {
            let _ = fs::remove_dir(&d);
        }
    }
    Ok(())
}

pub fn uninstall(game: &Path, log: &mut dyn FnMut(String)) -> Result<()> {
    let o = out_dirs(game);
    let exe_path = game.join(EXE);
    let backup = o.data.join("backup").join(EXE);
    match fs::read(&backup) {
        Ok(b) if sha256(&b) == EXE_SHA256 => {
            write_atomic(&exe_path, &b)?;
            log("Exécutable d'origine restauré depuis la sauvegarde.".into());
        }
        _ => {
            let exe = fs::read(&exe_path).map_err(err(&exe_path))?;
            if pe_import_name_offset(&exe, DLL_NAME).is_ok() {
                let fixed = rename_import(&exe, DLL_NAME, "VERSION.dll")?;
                write_atomic(&exe_path, &fixed)?;
                log("Import restauré dans l'exécutable (pas de sauvegarde valide).".into());
            }
        }
    }
    remove_outputs(game)?;
    if o.data.exists() {
        fs::remove_dir_all(&o.data).map_err(err(&o.data))?;
    }
    log("Patch désinstallé : le jeu est revenu à son état d'origine.".into());
    Ok(())
}

pub fn embedded_dll() -> Option<&'static [u8]> {
    #[cfg(embedded_dll)]
    return Some(include_bytes!(env!("RYZAFR_DLL_PATH")));
    #[cfg(not(embedded_dll))]
    None
}

#[cfg(test)]
mod t {
    use super::*;
    #[test]
    fn merge() {
        let en = "<?xml version=\"1.0\"?>\n<Root>\n\t<str String_No=\"1\" Text=\"One\"/>\n\t<str String_No=\"2\" Text=\"Two\"/>\n</Root>\n";
        let fr = vec!["<Root>\n\t<str String_No=\"2\" Text=\"Deux\"/>\n\t<str String_No=\"9\" Text=\"Neuf\"/>\n</Root>".to_string()];
        let m = merge_strings(en, &fr);
        assert_eq!(m, "<?xml version=\"1.0\"?>\n<Root>\n\t<str String_No=\"1\" Text=\"One\"/>\n\t<str String_No=\"2\" Text=\"Deux\"/>\n\t<str String_No=\"9\" Text=\"Neuf\"/>\n</Root>\n");
    }
    #[test]
    fn import_rename_roundtrip() {
        let game = std::env::var("HOME").unwrap() + "/Games/Atelier Ryza - Secret Trilogy DX/Atelier Ryza 1 DX/";
        let Some(exe) = [game.clone() + EXE, game + DATA_DIR + "/backup/" + EXE]
            .iter()
            .filter_map(|p| fs::read(p).ok())
            .find(|e| sha256(e) == EXE_SHA256)
        else {
            return;
        };
        let patched = rename_import(&exe, "VERSION.dll", DLL_NAME).unwrap();
        assert_eq!(patched.len(), exe.len());
        assert_eq!(exe.iter().zip(&patched).filter(|(a, b)| a != b).count(), 10);
        assert_eq!(rename_import(&patched, DLL_NAME, "VERSION.dll").unwrap(), exe);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn new_strings_go_inside_their_category_block() {
        let en = "<Root>\n\t<str String_No=\"655646\" Text=\"30\"/>\n\t<str String_No=\"655661\" Text=\"k\"/>\n\t<str String_No=\"720900\" Text=\"m\"/>\n\t<str String_No=\"65537\" Text=\"a\"/>\n</Root>\n";
        let fr = ["<Root><str String_No=\"655648\" Text=\"240\"/><str String_No=\"720999\" Text=\"z\"/><str String_No=\"655646\" Text=\"trente\"/></Root>".to_string()];
        let m = super::merge_strings(en, &fr);
        let ids: Vec<u32> = super::str_elements(&m).into_iter().map(|(n, _)| n).collect();
        assert_eq!(ids, [655646, 655648, 655661, 720900, 720999, 65537]);
        assert!(m.contains("Text=\"trente\"") && m.ends_with("</Root>\n"));
    }

    #[test]
    fn ultra_adds_levels_and_menu_labels() {
        let xml = b"<Root>\n\t<ShadowPreset Field=\"Default\" Type=\"High\" Width_1st=\"4096\" Height_1st=\"4096\"/>\n\t<ShadowPreset Field=\"S21\" Type=\"High\" Width_1st=\"4096\"/>\n</Root>";
        let out = String::from_utf8(super::ultra_preset("saves/graphicssetting/shadowpreset.xml", xml)).unwrap();
        assert!(out.contains("Type=\"High\" Width_1st=\"4096\" Height_1st=\"4096\""));
        assert!(out.contains("Type=\"Ultra\" Width_1st=\"8192\" Height_1st=\"8192\""));
        assert!(out.contains("Type=\"Max\" Width_1st=\"16384\""));
        assert_eq!(out.matches("Field=\"S21\"").count(), 1);
        assert_eq!(super::ultra_preset("saves/graphicssetting/aapreset.xml", xml), xml);

        let menu = b"<Root>\n\t<GraphicsMenu No=\"2\" key=\"GRAPHICS_FRAME_RATE_LIMIT\" default_value=\"1\" select4=\"STR_QUICK_MENU_DEFINE_282\" select5=\"STR_QUICK_MENU_DEFINE_286\" isEnablePS5=\"0\"/>\n\t<GraphicsMenu No=\"6\" key=\"GRAPHICS_QUALITY_SHADOW\" default_value=\"2\" select1=\"STR_QUICK_MENU_DEFINE_032\" select2=\"STR_QUICK_MENU_DEFINE_031\" select3=\"STR_QUICK_MENU_DEFINE_030\" isEnablePS5=\"0\"/>\n</Root>";
        let base = String::from_utf8(super::graphics_menu(menu, false)).unwrap();
        assert!(base.contains("select5=\"STR_QUICK_MENU_DEFINE_287\" select6=\"STR_QUICK_MENU_DEFINE_286\""));
        assert!(base.contains("select1=\"STR_QUICK_MENU_DEFINE_032\""));
        let ultra = String::from_utf8(super::graphics_menu(menu, true)).unwrap();
        assert!(ultra.contains("default_value=\"0\" select1=\"STR_QUICK_MENU_DEFINE_030\" select2=\"STR_QUICK_MENU_DEFINE_288\" select3=\"STR_QUICK_MENU_DEFINE_289\""));
    }
}
