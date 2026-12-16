use std::path::Path;
use std::process::Command;

fn write_icon_rc(ico_path: &Path, out_dir: &Path) -> Option<std::path::PathBuf> {
    let rc_path = out_dir.join("bong_icon.rc");
    let escaped = ico_path.to_string_lossy().replace('\\', "/");
    let content = format!("1 ICON \"{escaped}\"\n");
    std::fs::write(&rc_path, content).ok()?;
    Some(rc_path)
}

fn embed_windows_icon_gnu(ico_path: &Path, out_dir: &Path) {
    let Some(rc_path) = write_icon_rc(ico_path, out_dir) else {
        println!("cargo:warning=Failed to write bong_icon.rc");
        return;
    };
    let obj_path = out_dir.join("bong_icon.o");
    match Command::new("windres")
        .arg("-i")
        .arg(&rc_path)
        .arg("-o")
        .arg(&obj_path)
        .args(["-O", "coff"])
        .status()
    {
        Ok(status) if status.success() => {
            println!("cargo:rustc-link-arg-bin=bong={}", obj_path.display());
        }
        Ok(status) => {
            println!("cargo:warning=windres exited with {status}; skipping EXE icon");
        }
        Err(err) => {
            println!("cargo:warning=windres unavailable ({err}); skipping EXE icon");
        }
    }
}

fn embed_windows_icon_msvc(ico_path: &Path, out_dir: &Path) {
    let Some(rc_path) = write_icon_rc(ico_path, out_dir) else {
        println!("cargo:warning=Failed to write bong_icon.rc");
        return;
    };
    let res_path = out_dir.join("bong_icon.res");
    match Command::new("rc.exe")
        .arg("/nologo")
        .arg("/fo")
        .arg(&res_path)
        .arg(&rc_path)
        .status()
    {
        Ok(status) if status.success() => {
            println!("cargo:rustc-link-arg-bin=bong={}", res_path.display());
        }
        Ok(status) => {
            println!("cargo:warning=rc.exe exited with {status}; skipping EXE icon");
        }
        Err(err) => {
            println!("cargo:warning=rc.exe unavailable ({err}); skipping EXE icon");
        }
    }
}

fn main() {
    println!("cargo:rerun-if-changed=assets/bong.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    let ico_path = Path::new(&manifest_dir).join("assets").join("bong.ico");
    let out_dir = std::env::var("OUT_DIR").ok();

    match std::env::var("CARGO_CFG_TARGET_ENV").as_deref() {
        Ok("msvc") => {
            // Export `RTSSHooksCompatibility` from `bong.exe` so RTSSHooks64.dll reads it.
            println!("cargo:rustc-link-arg-bin=bong=/EXPORT:RTSSHooksCompatibility,DATA");
            if let Some(ref dir) = out_dir {
                if ico_path.exists() {
                    embed_windows_icon_msvc(&ico_path, Path::new(dir));
                }
            }
        }
        Ok("gnu") => {
            if let Some(ref dir) = out_dir {
                let out_path = Path::new(dir);
                let def_path = out_path.join("rtss.def");
                if std::fs::write(&def_path, "EXPORTS\n    RTSSHooksCompatibility DATA\n").is_ok() {
                    println!("cargo:rustc-link-arg-bin=bong={}", def_path.display());
                }
                if ico_path.exists() {
                    embed_windows_icon_gnu(&ico_path, out_path);
                }
            }
        }
        _ => {}
    }
}
