fn main() {
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        println!("cargo:rerun-if-changed=assets/capture-studio.ico");
        winresource::WindowsResource::new()
            .set("ProductName", "Capture Studio")
            .set("FileDescription", "Capture Studio")
            .set_icon("assets/capture-studio.ico")
            .compile_for("capture-studio")
            .expect("embed the Capture Studio application icon");
    }

    println!("cargo:rerun-if-changed=../native");
    println!("cargo:rerun-if-changed=../reference/destinova/audio");
    let mut cc = cc::Build::new();
    cc.include("../native/rnnoise2")
        .files([
            "../native/classic.c",
            "../native/strong.c",
            "../native/pack.c",
        ])
        .warnings(false)
        .opt_level(3);
    if cc.get_compiler().is_like_msvc() {
        cc.flag("/std:c11")
            .define("restrict", "__restrict")
            .define("_CRT_SECURE_NO_WARNINGS", None);
    }
    cc.compile("capture_noise");
}
