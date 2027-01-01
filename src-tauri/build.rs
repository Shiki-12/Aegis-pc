fn main() {
    tauri_build::build();
    emit_obfuscated_client_secret();
}

fn emit_obfuscated_client_secret() {
    println!("cargo:rerun-if-env-changed=AEGIS_CLIENT_APP_SECRET");
    println!("cargo:rerun-if-changed=../.env.build.local");

    let secret = std::env::var("AEGIS_CLIENT_APP_SECRET")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(read_client_secret_from_build_local)
        .unwrap_or_else(|| {
            panic!(
                "CLIENT_APP_SECRET is missing. Set AEGIS_CLIENT_APP_SECRET or add CLIENT_APP_SECRET to .env.build.local before compiling AegisPC."
            )
        });

    let bytes = secret.as_bytes();
    let mask = pseudo_random_mask(bytes.len());
    let xored: Vec<u8> = bytes.iter().zip(mask.iter()).map(|(b, m)| b ^ m).collect();

    let out_dir = std::env::var("OUT_DIR").expect("OUT_DIR missing");
    let dest = std::path::Path::new(&out_dir).join("client_secret.rs");
    let contents = format!(
        "pub const CLIENT_SECRET_MASK: [u8; {len}] = {mask:?};\n\
         pub const CLIENT_SECRET_XOR: [u8; {len}] = {xor:?};\n\
         pub fn deobfuscate_client_app_secret() -> String {{\n\
             let bytes: Vec<u8> = CLIENT_SECRET_XOR.iter().zip(CLIENT_SECRET_MASK.iter()).map(|(b, m)| b ^ m).collect();\n\
             String::from_utf8(bytes).unwrap_or_default()\n\
         }}\n",
        len = bytes.len(),
        mask = mask,
        xor = xored,
    );
    std::fs::write(dest, contents).expect("failed to write obfuscated client secret");
}

fn read_client_secret_from_build_local() -> Option<String> {
    let raw = std::fs::read_to_string("../.env.build.local").ok()?;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(value) = trimmed.strip_prefix("CLIENT_APP_SECRET=") {
            let value = value.trim().trim_matches('"').trim_matches('\'').to_string();
            if !value.is_empty() {
                return Some(value);
            }
        }
    }
    None
}

fn pseudo_random_mask(len: usize) -> Vec<u8> {
    let mut seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0xA5A5_5A5A_C3C3_3C3C)
        ^ (std::process::id() as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    (0..len)
        .map(|_| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1);
            ((seed >> 33) as u8).wrapping_add(17)
        })
        .collect()
}
