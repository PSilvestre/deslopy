//! Embed the matching skill in every executable. Installation is explicit and offline.
use std::fs;
use std::path::Path;
use std::process::ExitCode;

macro_rules! files {
    ($($path:literal),+) => {
        &[$(($path, include_str!(concat!("../skills/invariants/", $path)))),+]
    };
}

const FILES: &[(&str, &str)] = files!(
    "SKILL.md",
    "invariants.schema.json",
    "example/pyproject.toml",
    "example/invariants.toml",
    "example/catalog.py",
    "example/test_catalog.py",
    "example/timeline.py",
    "example/test_timeline.py"
);

pub(super) fn install(arguments: &[String]) -> Option<ExitCode> {
    let dir = match arguments {
        [flag, dir] if flag == "--install-skill" => dir.as_str(),
        [flag] => flag.strip_prefix("--install-skill=")?,
        _ => return None,
    };
    if dir.is_empty() || dir.starts_with('-') {
        return None;
    }
    Some(match extract(Path::new(dir)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{}: cannot install {dir}/invariants: {error}", crate::TOOL);
            ExitCode::from(2)
        }
    })
}

fn extract(parent: &Path) -> std::io::Result<()> {
    fs::create_dir_all(parent)?;
    let root = parent.join("invariants");
    fs::create_dir(&root)?;
    let write = || -> std::io::Result<()> {
        fs::create_dir(root.join("example"))?;
        for (name, content) in FILES {
            fs::write(root.join(name), content)?;
        }
        Ok(())
    };
    if let Err(error) = write() {
        let _ = fs::remove_dir_all(&root);
        return Err(error);
    }
    println!("Installed the deslopy {} skill in {}", env!("CARGO_PKG_VERSION"), root.display());
    Ok(())
}
