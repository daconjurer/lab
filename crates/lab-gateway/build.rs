//! Compiles the cell API's protos with `protox`, a protobuf compiler in Rust, so building needs no `protoc`; only a
//! gateway built with the `cell-api` feature has them.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(feature = "cell-api")]
    {
        const PROTOS: &str = "../../proto";
        println!("cargo:rerun-if-changed={PROTOS}");
        let descriptors = protox::compile(
            [
                "lab/cell/v1/cell.proto",
                "lab/heating/v1/heating.proto",
                "lab/stirring/v1/stirring.proto",
            ],
            [PROTOS],
        )?;
        tonic_prost_build::configure().compile_fds(descriptors)?;
    }
    Ok(())
}
