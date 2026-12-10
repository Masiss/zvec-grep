use crate::exec::report::output_options;
use std::error::Error;

#[cfg(target_os = "macos")]
use std::{ffi::OsString, os::unix::process::CommandExt, process::Command};

pub(crate) fn execute_config(args: zg_cli::ConfigArgs) -> Result<(), Box<dyn Error>> {
    use zg_cli::{ConfigAction, ModelAction, ProviderAction};
    let (label, reference, path) = match args.action {
        ConfigAction::Provider {
            action: ProviderAction::Set { reference, api_key },
        } => {
            let path = zg_engine::config::set_provider(&reference, &api_key)?;
            ("Provider", reference, path)
        }
        ConfigAction::Model {
            action:
                ModelAction::Set {
                    reference,
                    endpoint,
                    device,
                    default_model,
                },
        } => {
            let path = zg_engine::config::set_model(
                &reference,
                endpoint.as_deref(),
                device.map(Into::into),
                default_model,
            )?;
            ("Model", reference, path)
        }
    };
    zg_cli::write_config_result(
        zg_cli::stdout(),
        label,
        &reference,
        &path,
        output_options().color,
        zg_cli::stdout_supports_ansi(),
    )?;
    Ok(())
}
