mod catalog_main_oracle;
mod model2vec_main_oracle;
mod model_layer_bench;
mod real_model_smoke;

#[test]
fn cuda_release_defaults_to_automatic_device_selection() {
    use crate::domain::model::Device;
    let expected = if cfg!(all(
        feature = "cuda",
        any(target_os = "linux", target_os = "windows"),
        target_arch = "x86_64"
    )) {
        Some(Device::Auto)
    } else {
        None
    };
    assert_eq!(crate::models::default_runtime_device(), expected);
}
