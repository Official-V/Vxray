use std::path::{Path, PathBuf};

fn find_arch_file_recursive(
    dir: &Path,
    arch_dir: &str,
    file_name: &str,
    depth: usize,
) -> Option<PathBuf> {
    if depth == 0 {
        return None;
    }
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_arch_file_recursive(&path, arch_dir, file_name, depth - 1) {
                return Some(found);
            }
        } else if path.file_name().and_then(|n| n.to_str()) == Some(file_name)
            && path
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .map(|n| n.eq_ignore_ascii_case(arch_dir))
                .unwrap_or(false)
        {
            return Some(path);
        }
    }
    None
}

fn main() {
    // Embed Tauri's icon/version resources via tauri-build, but link the application
    // manifest ourselves for *every* local target (`cargo:rustc-link-arg`) instead of
    // only binaries (`cargo:rustc-link-arg-bins`). Otherwise `cargo test` lib/bin
    // harnesses lack a Common Controls v6 manifest and fail to load
    // `TaskDialogIndirect` from comctl32.dll with 0xc0000139.
    // Cargo's nested `<pkg>/<hash>/out` layout adds one extra directory level compared
    // with `<pkg>-<hash>/out`. tauri-build's hardcoded 3-parent walk therefore resolves
    // `target_dir` to `<profile>/build` and on GNU Windows runs
    // `fs::read_dir(target_dir.join("build"))`, which fails with os error 3 unless
    // `<profile>/build/build` exists. Create a plain empty directory (no cmd.exe,
    // no self-referential junction loop); WebView2Loader.dll is located and copied by
    // the post-tauri-build step below.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        if let Some(out_dir) = std::env::var_os("OUT_DIR").map(PathBuf::from) {
            let n3 = out_dir.ancestors().nth(3).map(Path::to_path_buf);
            if n3
                .as_ref()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
                == Some("build")
            {
                if let Some(build_root) = &n3 {
                    let _ = std::fs::create_dir_all(build_root.join("build"));
                }
            }
        }
    }

    let win_attrs = tauri_build::WindowsAttributes::new_without_app_manifest();
    tauri_build::try_build(tauri_build::Attributes::new().windows_attributes(win_attrs))
        .expect("failed to run tauri-build");

    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=app.manifest");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir =
        PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR set"));
    let manifest_path = manifest_dir
        .join("app.manifest")
        .to_string_lossy()
        .replace('\\', "/");
    let manifest_rc = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR set by Cargo"))
        .join("manifest-only.rc");
    std::fs::write(&manifest_rc, format!("1 24 \"{}\"\n", manifest_path))
        .expect("write manifest rc");
    embed_resource::compile_for_everything(&manifest_rc, embed_resource::NONE)
        .manifest_required()
        .expect("failed to embed Windows application manifest for all targets");

    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR set by Cargo"));
    let is_gnu = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu");
    if is_gnu {
        let arch_dir = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
            Ok("x86") => "x86",
            Ok("aarch64") => "arm64",
            _ => "x64",
        };
        if let Some(target_dir) = out_dir.ancestors().nth(4).map(Path::to_path_buf) {
            let build_root = target_dir.join("build");
            if let Some(dll) =
                find_arch_file_recursive(&build_root, arch_dir, "WebView2Loader.dll", 5)
            {
                let _ = std::fs::copy(&dll, out_dir.join("WebView2Loader.dll"));
                let _ = std::fs::copy(&dll, target_dir.join("WebView2Loader.dll"));
            }
        }
    }
}
