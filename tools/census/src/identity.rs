use std::{fs, path::Path};

/// Fingerprint executable inputs independently of checkout paths and commit IDs.
pub fn fingerprint(root: &Path) -> Result<u64, String> {
    let mut inputs = vec![
        "Cargo.toml".to_string(),
        "Cargo.lock".to_string(),
        "build.rs".to_string(),
    ];
    collect(root, &root.join("src"), &mut inputs)?;
    inputs.sort();
    let mut hash = 0xcbf29ce484222325u64;
    for relative in inputs {
        let path = root.join(&relative);
        if !fs::symlink_metadata(&path)
            .map_err(|e| format!("{}: {e}", path.display()))?
            .file_type()
            .is_file()
        {
            return Err(format!(
                "tool source must be a regular file: {}",
                path.display()
            ));
        }
        let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        for byte in relative
            .as_bytes()
            .iter()
            .copied()
            .chain([0])
            .chain((bytes.len() as u64).to_le_bytes())
            .chain(bytes)
        {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
        }
    }
    Ok(hash)
}

fn collect(root: &Path, directory: &Path, inputs: &mut Vec<String>) -> Result<(), String> {
    if !fs::symlink_metadata(directory)
        .map_err(|e| e.to_string())?
        .file_type()
        .is_dir()
    {
        return Err(format!(
            "tool source directory is missing or linked: {}",
            directory.display()
        ));
    }
    let mut entries = fs::read_dir(directory)
        .map_err(|e| e.to_string())?
        .map(|entry| entry.map(|e| e.path()).map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    entries.sort();
    for path in entries {
        let kind = fs::symlink_metadata(&path)
            .map_err(|e| e.to_string())?
            .file_type();
        if kind.is_dir() {
            collect(root, &path, inputs)?;
        } else if kind.is_file() {
            inputs.push(
                path.strip_prefix(root)
                    .map_err(|e| e.to_string())?
                    .to_str()
                    .ok_or("non-UTF8 tool source path")?
                    .replace('\\', "/"),
            );
        } else {
            return Err(format!(
                "unsupported linked tool source: {}",
                path.display()
            ));
        }
    }
    Ok(())
}
