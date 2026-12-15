fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    match std::env::var("CARGO_CFG_TARGET_ENV").as_deref() {
        Ok("msvc") => {
            // Export `RTSSHooksCompatibility` from `bong.exe` so RTSSHooks64.dll reads it.
            println!("cargo:rustc-link-arg-bin=bong=/EXPORT:RTSSHooksCompatibility,DATA");
        }
        Ok("gnu") => {
            if let Ok(out_dir) = std::env::var("OUT_DIR") {
                let def_path = std::path::Path::new(&out_dir).join("rtss.def");
                if std::fs::write(&def_path, "EXPORTS\n    RTSSHooksCompatibility DATA\n").is_ok() {
                    println!("cargo:rustc-link-arg-bin=bong={}", def_path.display());
                }
            }
        }
        _ => {}
    }
}
