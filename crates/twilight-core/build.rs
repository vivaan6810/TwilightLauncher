use std::{env, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=TwilightSession.java");
    let status = Command::new("java")
        .args([
            "-m",
            "jdk.compiler/com.sun.tools.javac.Main",
            "-proc:none",
            "-source",
            "8",
            "-target",
            "8",
            "-Xlint:-options",
            "-d",
        ])
        .arg(env::var_os("OUT_DIR").unwrap())
        .arg("TwilightSession.java")
        .status()
        .expect("Install JDK 17 or 21 and put java on PATH");
    assert!(
        status.success(),
        "Could not compile the Java session entry point"
    );
}
