use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

use pscc::Compiler;

fn main() {
    let file = workspace_dir().join("assets/papyrus/_openfo4_internal.psc");
    dbg!(&file);
    println!("cargo::rerun-if-changed={}", file.to_str().unwrap());

    let module = Compiler::new().compile_file(file).unwrap();
    let bytes = module.write();

    let out_dir = std::env::var("OUT_DIR").unwrap();
    std::fs::write(format!("{}{}", out_dir, "/openfo4_internal.pex"), bytes).unwrap();
}

fn workspace_dir() -> &'static Path {
    static DIR: LazyLock<PathBuf> = LazyLock::new(|| {
        let path = Command::new(env!("CARGO"))
            .arg("locate-project")
            .arg("--workspace")
            .arg("--message-format=plain")
            .output()
            .unwrap()
            .stdout;

        let path = Path::new(std::str::from_utf8(&path).unwrap().trim());
        path.parent().unwrap().to_owned()
    });

    &*DIR
}
