use std::{env, path::PathBuf, process::Command};

// Assemble the hand-written assembly with nasm and link it into the kernel.
fn main() {
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    for name in ["entry", "isr"] {
        let src = format!("src/arch/{name}.asm");
        let obj = out.join(format!("{name}.o"));
        let ok = Command::new("nasm")
            .args(["-f", "elf32", "-o"])
            .arg(&obj)
            .arg(&src)
            .status()
            .expect("nasm not found")
            .success();
        assert!(ok, "nasm failed on {src}");
        println!("cargo:rustc-link-arg={}", obj.display());
        println!("cargo:rerun-if-changed={src}");
    }
    println!("cargo:rerun-if-changed=linker.ld");
}
