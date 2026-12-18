use reqwest::blocking::Client;
use reqwest::StatusCode;
use serde_json::Value;
use std::fmt;
use std::thread;
use std::time::Duration;

use crate::files;

const PER_PAGE: u64 = 100;
// pause between page requests with --all, to stay clear of rate limits
const PAGE_PAUSE: Duration = Duration::from_millis(500);
// wait before the single retry of a rate limited request, unless the site asks for another
const RETRY_PAUSE: Duration = Duration::from_secs(30);
const MAX_RETRY_PAUSE: Duration = Duration::from_secs(120);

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

#[derive(Debug)]
pub struct Fetched<T> {
    // whatever was retrieved, even when a later request failed
    pub data: T,
    // lines for standard error about items that were left unfetched
    pub notices: Vec<String>,
    pub error: Option<WPError>,
}

// what happens while requesting, for whoever shows it to the user
pub enum Report<'a> {
    Step(&'a str),
    Warning(&'a str),
}

struct Page {
    text: String,
    total: Option<u64>,
    total_pages: Option<u64>,
}

// lenient on purpose: some sites wrap their JSON list in PHP notices
pub fn looks_like_records(text: &str) -> bool {
    let text = text.trim().trim_start_matches('\u{feff}');
    text.starts_with('[') || text.ends_with(']')
}

// how long to wait before retrying a rate limited request, from its Retry-After header
// None when the site asks for longer than is worth waiting
pub fn retry_wait(retry_after: Option<&str>) -> Option<Duration> {
    match retry_after.and_then(|value| value.trim().parse::<u64>().ok()) {
        Some(seconds) if seconds > MAX_RETRY_PAUSE.as_secs() => None,
        Some(seconds) => Some(Duration::from_secs(seconds.max(1))),
        None => Some(RETRY_PAUSE),
    }
}

// joins raw JSON lists as text, which keeps the escaping that extraction relies on
pub fn merge_lists(pages: &[String]) -> String {
    if pages.len() < 2 {
        return pages.concat();
    }
    let mut items = Vec::new();
    for page in pages {
        match page
            .trim()
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            Some(inner) if inner.trim().is_empty() => {}
            Some(inner) => items.push(inner),
            // not a clean list, so every page is kept as it came
            None => return pages.concat(),
        }
    }
    format!("[{}]", items.join(","))
}

fn document_urls(data: &Value) -> Vec<String> {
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
    url_list
}

pub struct WPClient {
    base_url: String,
    client: Client,
    download_requests: bool,
    all_pages: bool,
}
impl WPClient {
    pub fn new(base_url: String, download_requests: bool, all_pages: bool) -> WPClient {
        WPClient {
            base_url,
            client: Client::new(),
            download_requests,
            all_pages,
        }
    }
    fn records_endpoint(&self, records: &str) -> String {
        let url = self.base_url.to_owned();
        format!("{url}/wp-json/wp/v2/{records}?per_page={PER_PAGE}")
    }
    fn fetch(&self, url: &str, report: &dyn Fn(Report)) -> Result<Page, WPError> {
        let mut response = self.client.get(url).send().map_err(WPError::Request)?;
        if response.status() == StatusCode::TOO_MANY_REQUESTS {
            let retry_after = response.headers().get("retry-after");
            let wait = retry_wait(retry_after.and_then(|value| value.to_str().ok()));
            if let Some(wait) = wait {
                report(Report::Warning(&format!(
                    "Rate limited at {url}, retrying once after {}s",
                    wait.as_secs()
                )));
                thread::sleep(wait);
                response = self.client.get(url).send().map_err(WPError::Request)?;
            }
        }
        let status = response.status();
        if !status.is_success() {
            return Err(WPError::Status(url.to_string(), status));
        }
        let count_header = |name: &str| {
            let value = response.headers().get(name)?.to_str().ok()?;
            value.trim().parse::<u64>().ok()
        };
        let total = count_header("x-wp-total");
        let total_pages = count_header("x-wp-totalpages");
        let text = response.text().map_err(WPError::Request)?;
        if !looks_like_records(&text) {
            return Err(WPError::NotRecords(url.to_string()));
        }
        Ok(Page {
            text,
            total,
            total_pages,
        })
    }
    // requests the first page of a collection and, with --all, the pages that follow it
    fn fetch_collection(
        &self,
        name: &str,
        url: &str,
        report: &dyn Fn(Report),
    ) -> Fetched<Vec<String>> {
        let mut collection = Fetched {
            data: Vec::new(),
            notices: Vec::new(),
            error: None,
        };
        report(Report::Step(name));
        let first = match self.fetch(url, report) {
            Ok(page) => page,
            Err(e) => {
                collection.error = Some(e);
                return collection;
            }
        };
        collection.data.push(first.text);
        match first.total_pages {
            Some(total_pages) if total_pages > 1 && self.all_pages => {
                for page in 2..=total_pages {
                    report(Report::Step(&format!("{name} {page}/{total_pages}")));
                    thread::sleep(PAGE_PAUSE);
                    match self.fetch(&format!("{url}&page={page}"), report) {
                        Ok(next) => collection.data.push(next.text),
                        Err(e) => {
                            collection.error = Some(e);
                            break;
                        }
                    }
                }
            }
            Some(total_pages) if total_pages > 1 => {
                let total = match first.total {
                    Some(total) => total.to_string(),
                    None => format!("{total_pages} pages"),
                };
                collection.notices.push(format!(
                    "{name}: {PER_PAGE} of {total} fetched, use --all for the rest"
                ));
            }
            // --all depends on the X-WP-TotalPages header, so without it nothing more is requested
            None if self.all_pages => collection.notices.push(format!(
                "{name}: the site did not report a total, so only the first page (up to {PER_PAGE}) was fetched"
            )),
            _ => {}
        }
        collection
    }
    pub fn get_records_text(&self, report: &dyn Fn(Report)) -> Fetched<String> {
        let mut records = Fetched {
            data: String::new(),
            notices: Vec::new(),
            error: None,
        };
        for name in ["posts", "pages"] {
            let path = name.to_owned() + ".json";
            if let Some(file_text) = files::load_text(&path) {
                records.data += &file_text;
                continue;
            }
            let url = self.records_endpoint(name);
            let collection = self.fetch_collection(name, &url, report);
            let text = merge_lists(&collection.data);
            records.data += &text;
            records.notices.extend(collection.notices);
            if collection.error.is_some() {
                records.error = collection.error;
                break;
            }
            if self.download_requests {
                files::save_text(&path, &text);
            }
        }
        records
    }
    pub fn get_documents_list(&self, report: &dyn Fn(Report)) -> Fetched<Vec<String>> {
        let documents_path = "documents.json";
        let mut documents = Fetched {
            data: Vec::new(),
            notices: Vec::new(),
            error: None,
        };
        let (source, pages) = match files::load_text(documents_path) {
            Some(file_json) if file_json.len() > 0 => (documents_path.to_string(), vec![file_json]),
            _ => {
                let media_url = self.records_endpoint("media");
                let documents_url = format!("{media_url}&media_type=application");
                let collection = self.fetch_collection("documents", &documents_url, report);
                documents.notices = collection.notices;
                documents.error = collection.error;
                if self.download_requests && documents.error.is_none() {
                    files::save_text(documents_path, &merge_lists(&collection.data));
                }
                (documents_url, collection.data)
            }
        };
        for json in &pages {
            match serde_json::from_str::<Value>(json) {
                Ok(data) => documents.data.extend(document_urls(&data)),
                Err(_) => {
                    documents
                        .error
                        .get_or_insert(WPError::NotRecords(source.clone()));
                }
            }
        }
        documents.data.sort();
        documents
    }
}
