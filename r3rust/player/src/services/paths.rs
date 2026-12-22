//! Card-relative path rules shared by preferences and pickers.
use std::path::{Component, Path};

pub fn valid(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 2048
        && !path.contains(['\0', '\n', '\r', '\t'])
        && Path::new(path)
            .components()
            .all(|p| matches!(p,Component::Normal(s) if !s.to_string_lossy().starts_with('.')))
}
pub fn image(path: &str) -> bool {
    valid(path)
        && Path::new(path)
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|s| {
                ["jpg", "jpeg", "png"]
                    .iter()
                    .any(|e| s.eq_ignore_ascii_case(e))
            })
}
