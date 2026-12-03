#![cfg_attr(windows, windows_subsystem = "windows")]

#[allow(dead_code)]
mod afr;
mod core;
mod gui;

use std::path::{Path, PathBuf};

const USAGE: &str = "ryzafr-patcher                              interface graphique
ryzafr-patcher install <jeu> <traduction.afr> [--lang en] [--fsr] [--ultra] [--sharpness 0.2] [--dll RYZAFR.dll]
ryzafr-patcher uninstall <jeu>
ryzafr-patcher status <jeu>
ryzafr-patcher encode <fichier.xml> <fichier.xml.e>   chiffre un XML au format .e du jeu
ryzafr-patcher decode <fichier.e> <sortie>
ryzafr-patcher ebm <fichier.json> <fichier.ebm>       JSON gust_ebm -> .ebm";

#[cfg(windows)]
fn attach_console() {
    extern "system" {
        fn AttachConsole(pid: u32) -> i32;
    }
    unsafe { AttachConsole(u32::MAX) };
}

pub fn load_dll(explicit: Option<&Path>) -> Result<Vec<u8>, String> {
    if let Some(p) = explicit {
        return std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()));
    }
    if let Some(d) = core::embedded_dll() {
        return Ok(d.to_vec());
    }
    let next = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.join("ryzafr.dll")));
    next.and_then(|p| std::fs::read(p).ok()).ok_or_else(|| "ryzafr.dll introuvable à côté du patcheur".to_string())
}

fn cli(args: &[String]) -> Result<(), String> {
    let arg = |i: usize| args.get(i).map(PathBuf::from).ok_or(USAGE.to_string());
    let flag = |f: &str| args.iter().position(|a| a == f).and_then(|i| args.get(i + 1));
    let mut log = |m: String| println!("{m}");
    match args[0].as_str() {
        "install" => {
            let opts = core::Options {
                french_default: flag("--lang").is_none_or(|l| l != "en"),
                fsr: args.iter().any(|a| a == "--fsr"),
                ultra: args.iter().any(|a| a == "--ultra"),
                fsr_sharpness: flag("--sharpness").and_then(|s| s.parse().ok()).unwrap_or(0.2),
                ..Default::default()
            };
            let dll = load_dll(flag("--dll").map(Path::new))?;
            core::install_from(&arg(1)?, &arg(2)?, &opts, &dll, &mut log)
        }
        "uninstall" => core::uninstall(&arg(1)?, &mut log),
        "status" => {
            println!("{:?}", core::status(&arg(1)?));
            Ok(())
        }
        "encode" | "decode" | "ebm" => {
            let input = std::fs::read(arg(1)?).map_err(|e| e.to_string())?;
            let out = match args[0].as_str() {
                "encode" => gust::enc::encode(&input, &gust::enc::A21)?,
                "decode" => gust::enc::decode(&input, &gust::enc::A21)?,
                _ => gust::ebm::from_json(&String::from_utf8_lossy(&input))?.1,
            };
            std::fs::write(arg(2)?, out).map_err(|e| e.to_string())
        }
        _ => Err(USAGE.into()),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        gui::run();
        return;
    }
    #[cfg(windows)]
    attach_console();
    if let Err(e) = cli(&args) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
