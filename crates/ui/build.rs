fn main() {
    embed_resource::compile("../../assets/app.rc", embed_resource::NONE).manifest_optional().unwrap();
    // Windows gives the main thread 1 MB, which deep element trees overflow.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/STACK:8388608");
    }
}
