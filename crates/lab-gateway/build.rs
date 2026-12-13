//! Generates the Rust code of the SiLA 2 features from their feature definitions (FDL).

fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(feature = "sila2")]
    {
        // The standard test features, for the `sila_test_server` example: generated here, compiled only where the
        // example includes them, so the gateway never carries them.
        sila2_build::codegen::generator::Generator::builder()
            .features_dir("examples/features")
            .build()?;
    }
    Ok(())
}
