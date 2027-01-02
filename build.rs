//! Looks at the developer token for Apple Music before it is built into the program. Its value is never printed.
include!("src/token_form.rs");

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/token_form.rs");
    println!("cargo:rerun-if-env-changed=TERMI_PLAY_APPLE_TOKEN");
    let Some(t) = std::env::var_os("TERMI_PLAY_APPLE_TOKEN").filter(|t| !t.is_empty()) else { return };
    if !t.to_str().is_some_and(token_form) {
        eprintln!("TERMI_PLAY_APPLE_TOKEN isn't a developer token: that has three parts with dots between them. If it is the private key, it must never be in a build. Nothing was built, and the value isn't shown here.");
        std::process::exit(1);
    }
}
