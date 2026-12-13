//! Compile whisper.cpp (reconnaissance vocale hors ligne, `third_party/whisper.cpp`) et son petit pont
//! `native/whisper_shim.cpp`, avec les options de l'ancienne version C++ : processeur seul, AVX2,
//! bibliothèques statiques. Il faut CMake, Ninja et un compilateur C++ dans le PATH (MSYS2 MINGW64 sous Windows).
//! Sans la fonction « voice » (`--no-default-features`), rien n'est compilé.
use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn run(c: &mut Command) {
    let st = c.status().unwrap_or_else(|e| panic!("{c:?} : {e}"));
    assert!(st.success(), "{c:?} a échoué");
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=native/whisper_shim.cpp");
    println!("cargo:rerun-if-changed=native/aeria.rc");
    println!("cargo:rerun-if-env-changed=AERIA_VERSION");
    icon();
    if env::var_os("CARGO_FEATURE_VOICE").is_none() {
        return;
    }
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let src = root.join("third_party/whisper.cpp");
    assert!(src.join("CMakeLists.txt").exists(), "third_party/whisper.cpp est vide : git submodule update --init --depth 1");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let build = out.join("whisper");
    let x86 = env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86_64");
    if !build.join("build.ninja").exists() {
        let mut c = Command::new("cmake");
        c.args(["-G", "Ninja", "-S"]).arg(&src).arg("-B").arg(&build);
        for d in [
            "CMAKE_BUILD_TYPE=Release",
            "BUILD_SHARED_LIBS=OFF",
            "WHISPER_BUILD_TESTS=OFF",
            "WHISPER_BUILD_EXAMPLES=OFF",
            "WHISPER_BUILD_SERVER=OFF",
            "WHISPER_CCACHE=OFF",
            "GGML_CCACHE=OFF",
            "GGML_OPENMP=OFF",
            "GGML_NATIVE=OFF",
            "GGML_CUDA=OFF",
            "GGML_VULKAN=OFF",
            "GGML_OPENCL=OFF",
            "GGML_BLAS=OFF",
            "GGML_SYCL=OFF",
            "GGML_HIP=OFF",
            "GGML_MUSA=OFF",
        ] {
            c.arg(format!("-D{d}"));
        }
        if x86 {
            c.args(["-DGGML_AVX2=ON", "-DGGML_FMA=ON", "-DGGML_F16C=ON"]);
        }
        run(&mut c);
    }
    run(Command::new("cmake").arg("--build").arg(&build).args(["--target", "whisper"]));

    // Le pont : compilé à part, archivé dans OUT_DIR.
    let obj = out.join("whisper_shim.o");
    run(Command::new("g++")
        .args(["-c", "-O2", "-std=c++17"])
        .arg("-I")
        .arg(src.join("include"))
        .arg("-I")
        .arg(src.join("ggml/include"))
        .arg(root.join("native/whisper_shim.cpp"))
        .arg("-o")
        .arg(&obj));
    let lib = out.join("libaeria_shim.a");
    let _ = std::fs::remove_file(&lib);
    run(Command::new("ar").arg("crs").arg(&lib).arg(&obj));

    let dirs = [out.clone(), build.join("src"), build.join("ggml/src")];
    for d in &dirs {
        println!("cargo:rustc-link-search=native={}", d.display());
    }
    println!("cargo:rustc-link-lib=static=aeria_shim");
    println!("cargo:rustc-link-lib=static=whisper");
    // ggml se nomme sans « lib » sous MinGW (ggml.a) et avec ailleurs (libggml.a).
    for l in ["ggml", "ggml-cpu", "ggml-base"] {
        if build.join(format!("ggml/src/{l}.a")).exists() {
            println!("cargo:rustc-link-lib=static:+verbatim={l}.a");
        } else {
            println!("cargo:rustc-link-lib=static={l}");
        }
    }
    // libstdc++ en statique : pas de DLL à livrer à côté de l'exécutable.
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let o = Command::new("g++").arg("-print-file-name=libstdc++.a").output().expect("g++");
        let p = PathBuf::from(String::from_utf8_lossy(&o.stdout).trim());
        if let Some(d) = p.parent().filter(|d| d != &Path::new("")) {
            println!("cargo:rustc-link-search=native={}", d.display());
        }
        println!("cargo:rustc-link-lib=static=stdc++");
    } else {
        println!("cargo:rustc-link-lib=dylib=stdc++");
    }
}

/// Icône de l'exécutable : `native/aeria.rc` compilé par windres et lié tel quel (Windows seulement).
fn icon() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("aeria_res.o");
    run(Command::new("windres").current_dir(root.join("native")).arg("aeria.rc").arg("-O").arg("coff").arg("-o").arg(&out));
    println!("cargo:rerun-if-changed=assets/aeria.ico");
    println!("cargo:rustc-link-arg-bins={}", out.display());
}
