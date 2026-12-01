//! One-way import of legacy installation settings. New names always take precedence.
/// Re-exec before parsing CLI settings when an old installation supplies legacy variables.
/// `Command::envs` avoids mutating the process environment or requiring unsafe Rust.
pub fn import_legacy_environment() -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    let pairs: Vec<_> = std::env::vars_os().filter_map(|(key, value)| {
        let key = key.to_str()?.strip_prefix("YJUNIT_")?;
        let canonical = format!("ASTRIVA_{key}");
        std::env::var_os(&canonical).is_none().then_some((canonical, value))
    }).collect();
    if pairs.is_empty() { return Ok(()); }
    Err(std::process::Command::new(std::env::current_exe()?)
        .args(std::env::args_os().skip(1)).envs(pairs).exec())
}
