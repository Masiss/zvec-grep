use serde_json::Value;

use super::{
    AgentOptions, GUIDANCE_END, GUIDANCE_START, InstallError, RG_PERMISSION, SEARCH_PERMISSION,
    SHAPE_QWEN, context_warning, guidance_block, install_warning, is_managed_qwen,
    remove_jsonc_server, remove_marked_file, resolve_qwen_home, shaped_server, update_jsonc_server,
    write_marked_file,
};

pub(super) fn install_qwen(options: &AgentOptions) -> Result<(), InstallError> {
    let home = resolve_qwen_home()?;
    let path = home.join("settings.json");
    let server = qwen_server(options)?;
    update_jsonc_server(&path, &server, options.force, "Qwen Code", is_managed_qwen)?;
    if let Some(warning) = context_warning(&path, "QWEN.md")? {
        install_warning(&warning);
    }
    write_marked_file(
        &home.join("QWEN.md"),
        GUIDANCE_START,
        GUIDANCE_END,
        &guidance_block(SEARCH_PERMISSION, RG_PERMISSION, false, ""),
        true,
        None,
        None,
    )
}

pub(super) fn uninstall_qwen() -> Result<(), InstallError> {
    let home = resolve_qwen_home()?;
    remove_jsonc_server(&home.join("settings.json"), "Qwen Code", is_managed_qwen)?;
    remove_marked_file(&home.join("QWEN.md"), GUIDANCE_START, GUIDANCE_END)
}

fn qwen_server(options: &AgentOptions) -> Result<Value, InstallError> {
    shaped_server(options, SHAPE_QWEN)
}
