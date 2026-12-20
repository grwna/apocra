fn main() {
    println!("cargo:rerun-if-changed=assets");
    // Embeds the icons and manifest (DPI awareness, modern common controls).
    if std::env::var("CARGO_CFG_WINDOWS").is_ok() {
        embed_resource::compile("assets/app.rc", embed_resource::NONE)
            .manifest_required()
            .expect("failed to embed Windows resources");
    }
}
