use std::fs;
use std::path::Path;

// the cache files are a convenience, so failing to write one is not an error
pub fn save_text(path: &Path, json_text: &str) {
    let _ = fs::write(path, json_text);
}
pub fn load_text(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok()
}
