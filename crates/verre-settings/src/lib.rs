use std::path::Path;

use verre_core::config::Config;

pub fn run(config_path: &Path, config: &Config) {
    log::info!(
        "settings opened for {} (config version {})",
        config_path.display(),
        config.version
    );
}
