fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(feature = "browser")]
    {
        println!("cargo:rerun-if-changed=proto/zorki.proto");
        println!("cargo:rerun-if-changed=../web/dist");
        if !std::path::Path::new("../web/dist/index.html").is_file() {
            return Err("build the frontend first with npm --prefix apps/web run build".into());
        }

        let mut config = prost_build::Config::new();
        config.protoc_executable(protoc_bin_vendored::protoc_bin_path()?);
        tonic_prost_build::configure()
            .build_client(false)
            .compile_with_config(config, &["proto/zorki.proto"], &["proto"])?;
    }
    Ok(())
}
