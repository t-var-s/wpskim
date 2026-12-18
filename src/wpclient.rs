use reqwest::blocking::Client;
use reqwest::StatusCode;
use serde_json::Value;
use std::fmt;

use crate::files;

#[derive(Debug)]
pub enum WPError {
    Request(reqwest::Error),
    Status(String, StatusCode),
    NotRecords(String),
}
impl fmt::Display for WPError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            WPError::Request(e) => match e.url() {
                Some(url) => write!(f, "Error connecting to {url}"),
                None => write!(f, "Error downloading content"),
            },
            WPError::Status(url, status) => match *status {
                StatusCode::NOT_FOUND => {
                    write!(f, "No WordPress REST API found at {url} ({status})")
                }
                StatusCode::TOO_MANY_REQUESTS => write!(f, "Rate limited at {url} ({status})"),
                _ => write!(f, "Error {status} from {url}"),
            },
            WPError::NotRecords(source) => {
                write!(f, "No WordPress records at {source}: not a JSON list")
            }
        }
    }
}

// lenient on purpose: some sites wrap their JSON list in PHP notices
pub fn looks_like_records(text: &str) -> bool {
    let text = text.trim().trim_start_matches('\u{feff}');
    text.starts_with('[') || text.ends_with(']')
}

pub struct WPClient {
    base_url: String,
    client: Client,
    download_requests: bool,
}
impl WPClient {
    pub fn new(base_url: String, download_requests: bool) -> WPClient {
        WPClient {
            base_url,
            client: Client::new(),
            download_requests,
        }
    }
    fn records_endpoint(&self, records: &str) -> String {
        let url = self.base_url.to_owned();
        format!("{url}/wp-json/wp/v2/{records}?per_page=100")
    }
    fn fetch(&self, url: &str) -> Result<String, WPError> {
        let response = self.client.get(url).send().map_err(WPError::Request)?;
        let status = response.status();
        if !status.is_success() {
            return Err(WPError::Status(url.to_string(), status));
        }
        let text = response.text().map_err(WPError::Request)?;
        if !looks_like_records(&text) {
            return Err(WPError::NotRecords(url.to_string()));
        }
        Ok(text)
    }
    pub fn get_records_text(&self) -> Result<String, WPError> {
        let mut text = String::new();
        for name in vec!["posts", "pages"] {
            let path = name.to_owned() + ".json";
            match files::load_text(&path) {
                Some(file_text) => {
                    text = text + &file_text;
                    continue;
                }
                None => (),
            };
            let url = self.records_endpoint(name);
            let response_text = self.fetch(&url)?;
            text = text + &response_text;
            if self.download_requests {
                files::save_text(&path, &response_text);
            }
        }
        return Ok(text);
    }
    pub fn get_documents_list(&self) -> Result<Vec<String>, WPError> {
        let documents_path = "documents.json";
        let (source, json) = match files::load_text(documents_path) {
            Some(file_json) if file_json.len() > 0 => (documents_path.to_string(), file_json),
            _ => {
                let media_url = self.records_endpoint("media");
                let documents_url = format!("{media_url}&media_type=application");
                let json = self.fetch(&documents_url)?;
                if self.download_requests {
                    files::save_text(documents_path, &json);
                }
                (documents_url, json)
            }
        };
        let data: Value = serde_json::from_str(&json).map_err(|_| WPError::NotRecords(source))?;
        let mut url_list: Vec<String> = Vec::new();
        if let Some(list) = data.as_array() {
            for item in list {
                if let Some(guid) = item["guid"].as_object() {
                    if let Some(rendered) = guid["rendered"].as_str() {
                        url_list.push(rendered.to_string())
                    }
                }
            }
        }
        url_list.sort();
        return Ok(url_list);
    }
}
