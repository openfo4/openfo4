use std::process::Command;

use chrono::{Datelike, Utc};

type Error = Box<dyn std::error::Error>;

fn main() -> Result<(), Error> {
    let version = git_version()?;

    let date = Utc::now();
    let date = date.date_naive();
    let date = format!("{}-{}-{}", date.year(), date.month(), date.day());
    let rustc = rustc_version()?;
    let target = std::env::var("TARGET")?;

    println!("cargo:rustc-env=OPENFO4_BUILD_VERSION={version}");
    println!("cargo:rustc-env=OPENFO4_BUILD_DATE={date}");
    println!("cargo:rustc-env=OPENFO4_BUILD_RUSTC={rustc}");
    println!("cargo:rustc-env=OPENFO4_BUILD_TARGET={target}");

    Ok(())
}

fn git_version() -> Result<String, Error> {
    let output = Command::new("git")
        .args(&["describe", "--tags", "--always"])
        .output()?;
    let s = std::str::from_utf8(&output.stdout)?;
    Ok(s.trim().to_owned())
}

fn rustc_version() -> Result<String, Error> {
    let rustc = std::env::var("RUSTC")?;
    let output = Command::new(rustc).args(&["--version"]).output()?;
    let s = std::str::from_utf8(&output.stdout)?;
    Ok(s.trim().to_owned())
}
