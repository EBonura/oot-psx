use std::{
    collections::BTreeSet,
    fs,
    path::{Component, Path},
};

pub struct Proof {
    pub manifest: String,
    pub digest: String,
    pub files: usize,
}

/// The frozen manifest pins original build inputs without embedding their content.
pub fn verify(port: &Path, ledger: &str) -> Result<Proof, String> {
    let setting = |name: &str| {
        ledger
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .ok_or_else(|| format!("missing shipping asset binding {name}"))
    };
    let manifest = setting("# shipping-assets-manifest=")?;
    let digest = setting("# shipping-assets-sha256=")?;
    let path = Path::new(manifest);
    let bytes = fs::read(path).map_err(|e| format!("asset manifest: {e}"))?;
    if sha256(&bytes) != digest {
        return Err("shipping asset manifest changed".into());
    }
    let receipt_path = setting("# shipping-assets-receipt=")?;
    let receipt_digest = setting("# shipping-assets-receipt-sha256=")?;
    let shipping_bin = setting("# shipping-assets-bin-sha256=")?;
    let shipping_source = setting("# shipping-assets-source-head=")?;
    let receipt = fs::read(receipt_path).map_err(|e| format!("asset receipt: {e}"))?;
    let receipt_text = std::str::from_utf8(&receipt).map_err(|_| "non-UTF8 asset receipt")?;
    if sha256(&receipt) != receipt_digest
        || ![digest, shipping_bin, shipping_source]
            .iter()
            .all(|field| !field.is_empty() && receipt_text.contains(field))
    {
        return Err("shipping asset receipt, source or BIN binding changed".into());
    }
    let root = path.parent().ok_or("asset manifest has no parent")?;
    let text = std::str::from_utf8(&bytes).map_err(|_| "non-UTF8 asset manifest")?;
    let mut names = BTreeSet::new();
    for line in text.lines() {
        let (hash, name) = line
            .split_once("  ")
            .ok_or("malformed SHA256 asset manifest")?;
        if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("invalid asset SHA256".into());
        }
        let relative = Path::new(name);
        if relative
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
            || !names.insert(name.to_string())
        {
            return Err("duplicate or unsafe asset manifest path".into());
        }
        let (family, suffix) = name.split_once('/').ok_or("asset path lacks family")?;
        let current = match family {
            "shipping-data" => port.join("data").join(suffix),
            "shipping-pack" => port.join("dist/pak").join(suffix),
            _ => return Err("unknown asset manifest family".into()),
        };
        check(&root.join(name), hash)?;
        // A source-only checkout may select a frozen shipping build. A checkout
        // with materialized assets must additionally match its own build inputs.
        if fs::symlink_metadata(if family == "shipping-data" {
            port.join("data")
        } else {
            port.join("dist/pak")
        })
        .is_ok()
        {
            check(&current, hash)?;
        }
    }
    if names.is_empty() {
        return Err("empty shipping asset manifest".into());
    }
    let mut actual = BTreeSet::new();
    for family in ["shipping-data", "shipping-pack"] {
        collect(root, &root.join(family), &mut actual)?;
    }
    if actual != names {
        return Err("shipping asset file set changed".into());
    }
    for (family, selected) in [
        ("shipping-data", port.join("data")),
        ("shipping-pack", port.join("dist/pak")),
    ] {
        if fs::symlink_metadata(&selected).is_ok() {
            let selected = selected
                .canonicalize()
                .map_err(|e| format!("selected assets: {e}"))?;
            let mut selected_names = BTreeSet::new();
            collect(&selected, &selected, &mut selected_names)?;
            let expected: BTreeSet<_> = names
                .iter()
                .filter_map(|name| name.strip_prefix(&format!("{family}/")).map(String::from))
                .collect();
            if selected_names != expected {
                return Err(format!("selected {family} file set changed"));
            }
        }
    }
    Ok(Proof {
        manifest: manifest.into(),
        digest: digest.into(),
        files: names.len(),
    })
}

fn check(path: &Path, hash: &str) -> Result<(), String> {
    if !fs::symlink_metadata(path)
        .map_err(|e| format!("asset {}: {e}", path.display()))?
        .file_type()
        .is_file()
    {
        return Err(format!(
            "asset is linked or not regular: {}",
            path.display()
        ));
    }
    if sha256(&fs::read(path).map_err(|e| e.to_string())?) != hash {
        return Err(format!("asset content changed: {}", path.display()));
    }
    Ok(())
}

fn collect(root: &Path, directory: &Path, names: &mut BTreeSet<String>) -> Result<(), String> {
    if !fs::symlink_metadata(directory)
        .map_err(|e| e.to_string())?
        .file_type()
        .is_dir()
    {
        return Err(format!(
            "asset directory missing or linked: {}",
            directory.display()
        ));
    }
    for entry in fs::read_dir(directory).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let kind = fs::symlink_metadata(&path)
            .map_err(|e| e.to_string())?
            .file_type();
        if kind.is_dir() {
            collect(root, &path, names)?;
        } else if kind.is_file() {
            names.insert(
                path.strip_prefix(root)
                    .map_err(|e| e.to_string())?
                    .to_str()
                    .ok_or("non-UTF8 asset path")?
                    .replace('\\', "/"),
            );
        } else {
            return Err(format!("unsupported linked asset: {}", path.display()));
        }
    }
    Ok(())
}

/// SHA256 compression and padding, used to verify the retained content manifest.
pub fn sha256(bytes: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut padded = bytes.to_vec();
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&(bytes.len() as u64).wrapping_mul(8).to_be_bytes());
    for chunk in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (index, word) in chunk.chunks_exact(4).enumerate() {
            w[index] = u32::from_be_bytes(word.try_into().unwrap());
        }
        for index in 16..64 {
            let x = w[index - 15];
            let y = w[index - 2];
            let s0 = x.rotate_right(7) ^ x.rotate_right(18) ^ (x >> 3);
            let s1 = y.rotate_right(17) ^ y.rotate_right(19) ^ (y >> 10);
            w[index] = w[index - 16]
                .wrapping_add(s0)
                .wrapping_add(w[index - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
        for index in 0..64 {
            let first = h
                .wrapping_add(e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25))
                .wrapping_add((e & f) ^ (!e & g))
                .wrapping_add(K[index])
                .wrapping_add(w[index]);
            let second = (a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22))
                .wrapping_add((a & b) ^ (a & c) ^ (b & c));
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(first);
            d = c;
            c = b;
            b = a;
            a = first.wrapping_add(second);
        }
        for (value, add) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *value = value.wrapping_add(add);
        }
    }
    state.iter().map(|value| format!("{value:08x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_standard_vectors_and_multiblock_padding() {
        assert_eq!(
            sha256(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn shipping_assets_require_immutable_manifest_and_exact_current_file_sets() {
        let root = std::env::temp_dir().join(format!("oot-assets-{}", std::process::id()));
        let port = root.join("port");
        fs::create_dir_all(root.join("shipping-data/text")).unwrap();
        fs::create_dir_all(root.join("shipping-pack")).unwrap();
        fs::create_dir_all(port.join("data/text")).unwrap();
        fs::create_dir_all(port.join("dist/pak")).unwrap();
        let source = b"retained build input";
        for path in [
            "shipping-data/text/root.omsg",
            "shipping-pack/room_0.psxc",
            "port/data/text/root.omsg",
            "port/dist/pak/room_0.psxc",
        ] {
            fs::write(root.join(path), source).unwrap();
        }
        let manifest = root.join("shipping-assets.sha256");
        let content = format!(
            "{}  shipping-data/text/root.omsg\n{}  shipping-pack/room_0.psxc\n",
            sha256(source),
            sha256(source)
        );
        fs::write(&manifest, &content).unwrap();
        let receipt = root.join("receipt.md");
        let receipt_text = format!(
            "{} shipping-bin shipping-source",
            sha256(content.as_bytes())
        );
        fs::write(&receipt, &receipt_text).unwrap();
        let ledger = format!(
            "# shipping-assets-manifest={}\n# shipping-assets-sha256={}\n# shipping-assets-receipt={}\n# shipping-assets-receipt-sha256={}\n# shipping-assets-bin-sha256=shipping-bin\n# shipping-assets-source-head=shipping-source\n",
            manifest.display(), sha256(content.as_bytes()), receipt.display(), sha256(receipt_text.as_bytes())
        );
        assert_eq!(verify(&port, &ledger).unwrap().files, 2);
        fs::write(port.join("dist/pak/room_1.psxc"), source).unwrap();
        assert!(verify(&port, &ledger)
            .err()
            .unwrap()
            .contains("file set changed"));
        fs::remove_file(port.join("dist/pak/room_1.psxc")).unwrap();
        fs::write(port.join("data/text/root.omsg"), b"changed").unwrap();
        assert!(verify(&port, &ledger)
            .err()
            .unwrap()
            .contains("content changed"));
        fs::remove_file(port.join("data/text/root.omsg")).unwrap();
        assert!(verify(&port, &ledger).is_err());
        fs::remove_dir_all(port.join("data")).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("absent-data"), port.join("data")).unwrap();
            assert!(verify(&port, &ledger).is_err());
            fs::remove_file(port.join("data")).unwrap();
            std::os::unix::fs::symlink(root.join("shipping-data"), port.join("data")).unwrap();
            assert!(verify(&port, &ledger).is_ok());
            std::os::unix::fs::symlink(
                root.join("shipping-pack/room_0.psxc"),
                root.join("shipping-data/text/alias.omsg"),
            )
            .unwrap();
            assert!(verify(&port, &ledger).is_err());
            fs::remove_file(root.join("shipping-data/text/alias.omsg")).unwrap();
            fs::remove_file(port.join("data")).unwrap();
        }
        assert!(verify(&port, &ledger).is_ok());
        fs::write(&manifest, "changed manifest").unwrap();
        assert!(verify(&port, &ledger)
            .err()
            .unwrap()
            .contains("manifest changed"));
        assert!(verify(&port, "").is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
