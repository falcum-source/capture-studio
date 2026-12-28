fn main() {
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
