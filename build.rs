fn main() {
    println!("cargo:rerun-if-changed=packaging/windows/vie-voices.rc");
    println!("cargo:rerun-if-changed=packaging/windows/vie-voices.ico");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile_for(
            "packaging/windows/vie-voices.rc",
            ["vie-desktop"],
            embed_resource::NONE,
        )
        .manifest_required()
        .expect("embed the Vie Voices icon");
    }
}
