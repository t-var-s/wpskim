use std::fs;

// the cache files are a convenience, so failing to write one is not an error
pub fn save_text(path: &str, json_text: &str) {
    let _ = fs::write(path, json_text);
}
pub fn load_text(path: &str) -> Option<String> {
    fs::read_to_string(path).ok()
}
