//! Compiles the schema in `proto/` to a descriptor set the crate embeds, with
//! protox: no protoc on the machine that builds it. Encoded by protox itself,
//! which keeps the schema's own options (prost-types' messages would drop them).

fn main() {
    println!("cargo:rerun-if-changed=proto");
    let descriptors = protox::Compiler::new(["proto"])
        .expect("the proto folder")
        .include_imports(true)
        .include_source_info(true)
        .open_files(["immersive_map/style/v1/style_file.proto"])
        .unwrap_or_else(|error| panic!("the .imstyle schema does not compile: {error}"))
        .encode_file_descriptor_set();
    let out = std::env::var("OUT_DIR").expect("OUT_DIR");
    std::fs::write(format!("{out}/style_file.binpb"), descriptors)
        .expect("the descriptor set written");
}
