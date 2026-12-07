use std::env;

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    println!("cargo:rerun-if-changed=packaging/windows/vie.rc");
    println!("cargo:rerun-if-changed=packaging/windows/vie.ico");
    embed_resource::compile_for(
        "packaging/windows/vie.rc",
        ["vie-desktop"],
        embed_resource::NONE,
    )
    .manifest_required()
    .expect("compile the Vie Windows icon");

    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        // GPUI startup can exceed the default 1 MiB stack in debug builds.
        println!("cargo:rustc-link-arg-bin=vie-desktop=/STACK:16777216");
    }
}
