// build.rs — 用 windres 把 senbao.rc（应用图标）编成 COFF 目标并链进产物。
// 没有这一步，Windows 产物没有任何图标资源：窗口、任务栏、语言指示都只能用系统默认图标。
use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("senbao_res.o");
    // windres 优先从 PATH 找，找不到用本机 llvm-mingw 的固定路径
    let home = env::var("HOME").unwrap_or_default();
    let candidates = [
        "x86_64-w64-mingw32-windres".to_string(),
        format!("{home}/workspace/tools/llvm-mingw/bin/x86_64-w64-mingw32-windres"),
    ];
    let mut done = false;
    for cand in &candidates {
        match Command::new(cand)
            .current_dir(&manifest)
            .args(["senbao.rc", "-O", "coff", "-o"])
            .arg(&out)
            .status()
        {
            Ok(s) if s.success() => {
                done = true;
                break;
            }
            _ => continue,
        }
    }
    assert!(done, "windres 编译 senbao.rc 失败");
    println!("cargo:rustc-link-arg={}", out.display());
    println!("cargo:rerun-if-changed=senbao.rc");
    println!("cargo:rerun-if-changed=senbao.ico");
    println!("cargo:rerun-if-changed=senbao.manifest");
}
