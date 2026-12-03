fn main() -> gust::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (pak, filter, out) = (std::path::Path::new(&a[0]), a[1].to_lowercase(), std::path::Path::new(&a[2]));
    let mut p = gust::pak::Pak::open(pak)?;
    let picked: Vec<(usize, String)> = p.entries.iter().enumerate().filter(|(_, e)| e.path.contains(&filter)).map(|(i, e)| (i, e.path.clone())).collect();
    for (i, path) in picked {
        let dst = out.join(path.trim_start_matches('/'));
        std::fs::create_dir_all(dst.parent().unwrap()).map_err(|e| e.to_string())?;
        std::fs::write(&dst, p.read(i)?).map_err(|e| e.to_string())?;
        println!("{path}");
    }
    Ok(())
}
