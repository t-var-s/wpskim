use crate::test_data::JSON_TEXT;
use crate::wpclient::{looks_like_records, merge_lists, retry_wait, Report, WPError};
use crate::Extract;
use crate::WPClient;
use reqwest::StatusCode;
use std::cell::RefCell;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use std::{env, process};

const MORE_PAGES: &str = "X-WP-Total: 250\r\nX-WP-TotalPages: 3\r\n";
const TWO_PAGES: &str = "X-WP-Total: 150\r\nX-WP-TotalPages: 2\r\n";
const RETRY_SOON: &str = "Retry-After: 1\r\n";
const RETRY_AFTER_TOO_LONG: &str = "Retry-After: 600\r\n";
const ONE_PAGE: &str = "X-WP-Total: 1\r\nX-WP-TotalPages: 1\r\n";

// answers one request per reply, in order, as (status line, extra headers, body)
// and returns its base URL along with the request lines it received
fn serve(
    replies: Vec<(&'static str, &'static str, &'static str)>,
) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let received = requests.clone();
    thread::spawn(move || {
        for (status_line, headers, body) in replies {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut buffer = [0; 1024];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                match stream.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => request.extend_from_slice(&buffer[..n]),
                }
            }
            let request = String::from_utf8_lossy(&request).to_string();
            let request_line = request.lines().next().unwrap_or("").to_string();
            received.lock().unwrap().push(request_line);
            let response = format!(
                "HTTP/1.1 {status_line}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });
    (base_url, requests)
}
fn serve_once(status_line: &'static str, body: &'static str) -> String {
    serve(vec![(status_line, "", body)]).0
}
fn no_progress(_: Report) {}

// a new empty directory for each test that needs one, removed when the test ends
struct TestDir(PathBuf);
impl TestDir {
    fn new() -> TestDir {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = env::temp_dir().join(format!("wpskim-test-{}-{id}", process::id()));
        fs::create_dir_all(&path).unwrap();
        TestDir(path)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

// a client that never reads the posts.json, pages.json or documents.json of the directory the tests run in
fn client(base_url: String, all_pages: bool) -> WPClient {
    let never_created = env::temp_dir().join(format!("wpskim-test-{}-no-files", process::id()));
    WPClient::new(base_url, false, all_pages).with_files_dir(&never_created)
}

#[test]
fn extract() {
    let extract = Extract::new(
        String::from(JSON_TEXT),
        String::from("https://wordpress.org"),
    );
    let url_list = extract.url_list();
    let email_list = extract.email_list();
    assert_eq!(
        url_list,
        [
            "https://wp.me/P1OHUb-4pI",
            "https://www.bluehost.com/wordpress-hosting",
            "https://www.dreamhost.com/wordpress-hosting/",
            "https://www.siteground.com/wordpress-hosting.htm",
        ]
    );
    assert_eq!(email_list, ["hosting@wordpress.org"]);
}
#[test]
fn own_links_are_skipped_whatever_their_scheme() {
    let text = r#"<a href=\"http:\/\/site.example\/a\"> <a href=\"https:\/\/site.example\/b\">
        <a href=\"https:\/\/shop.site.example\/c\"> <img src=\"https:\/\/cdn.example\/site.example\/d.png\">"#;
    for base_url in ["http://site.example", "https://site.example"] {
        let extract = Extract::new(String::from(text), String::from(base_url));
        assert_eq!(
            extract.url_list(),
            [
                "https://cdn.example/site.example/d.png",
                "https://shop.site.example/c",
            ]
        );
    }
}
#[test]
fn own_image_copies_on_the_jetpack_cdn_are_skipped() {
    let text = r#"<img src=\"https:\/\/i0.wp.com\/site.example\/a.png?resize=300%2C200&#038;ssl=1\">
        <img src=\"https:\/\/i2.wp.com\/site.example\/b.png\"> <img src=\"https:\/\/i0.wp.com\/other.example\/c.png\">"#;
    let extract = Extract::new(String::from(text), String::from("http://site.example"));
    assert_eq!(
        extract.url_list(),
        ["https://i0.wp.com/other.example/c.png"]
    );
}
#[test]
fn links_are_read_as_a_browser_shows_them() {
    let text = r#"<a href=\"https:\/\/a.example\/?x=1&amp;y=2&#038;z=3\">a<\/a>
        <a href=\"https:\/\/b.example\/caf\u00e9-\u2013-1.png\">b<\/a>
        see https:\/\/c.example\/page\nand \u201chttps:\/\/d.example\/quoted\u201d
        and https:\/\/e.example\/more&#8230; or https:\/\/f.example\/last&nbsp;one"#;
    let extract = Extract::new(String::from(text), String::from("https://site.example"));
    assert_eq!(
        extract.url_list(),
        [
            "https://a.example/?x=1&y=2&z=3",
            "https://b.example/café-–-1.png",
            "https://c.example/page",
            "https://d.example/quoted",
            "https://e.example/more",
            "https://f.example/last",
        ]
    );
}
#[test]
fn only_real_addresses_are_listed_as_emails() {
    let text = r#"<a href=\"mailto:Info@Site.example?subject=Hello\">info@site.example<\/a>.
        write to\u00a0press@site.example, or to&nbsp;sales@site.example.&nbsp;Or
        &#104;idden&#x40;site.example
        https:\/\/www.youtube.com\/@channel https:\/\/social.example\/@user\/
        https:\/\/www.npmjs.com\/package\/@scope\/name.js
        https:\/\/photos.example\/98119031@N00\/1 <img src=\"logo@2x.png\">"#;
    let extract = Extract::new(String::from(text), String::from("https://site.example"));
    assert_eq!(
        extract.email_list(),
        [
            "hidden@site.example",
            "info@site.example",
            "press@site.example",
            "sales@site.example",
        ]
    );
}
#[test]
fn unreachable_url() {
    let base_url = String::from("https://w6pmcxbvbsyekqw6pmcx7jxckk.com");
    let wpjson = client(base_url.clone(), false);
    match wpjson.get_records_text(&no_progress).error {
        None => panic!("No error for non-existing URL"),
        Some(WPError::Request(e)) => {
            match e.url() {
                Some(s) => {
                    assert!(s.to_string().contains(&base_url));
                }
                None => {
                    panic!("Found no URL to output for error")
                }
            };
        }
        Some(e) => panic!("Unexpected error: {e}"),
    }
}
#[test]
fn not_found_is_an_error() {
    let base_url = serve_once("404 Not Found", "<html>nothing here</html>");
    let wpjson = client(base_url.clone(), false);
    match wpjson.get_records_text(&no_progress).error {
        Some(e @ WPError::Status(..)) => {
            let message = e.to_string();
            assert!(message.starts_with("No WordPress REST API found at "));
            assert!(message.contains(&base_url));
            assert!(message.contains("404"));
        }
        other => panic!("Expected a status error, got {other:?}"),
    }
}
#[test]
fn rate_limit_is_an_error() {
    let (base_url, requests) = serve(vec![("429 Too Many Requests", RETRY_AFTER_TOO_LONG, "[]")]);
    let wpjson = client(base_url, false);
    match wpjson.get_records_text(&no_progress).error {
        Some(e @ WPError::Status(..)) => assert!(e.to_string().starts_with("Rate limited at ")),
        other => panic!("Expected a status error, got {other:?}"),
    }
    assert_eq!(requests.lock().unwrap().len(), 1);
}
#[test]
fn rate_limit_is_retried_once() {
    let (base_url, requests) = serve(vec![
        ("429 Too Many Requests", RETRY_SOON, "[]"),
        ("200 OK", ONE_PAGE, "[{\"id\":1}]"),
        ("200 OK", ONE_PAGE, "[{\"id\":9}]"),
    ]);
    let warnings = RefCell::new(Vec::new());
    let report = |report: Report| {
        if let Report::Warning(warning) = report {
            warnings.borrow_mut().push(warning.to_string());
        }
    };
    let wpjson = client(base_url, false);
    let records = wpjson.get_records_text(&report);
    assert!(records.error.is_none());
    assert_eq!(records.data, "[{\"id\":1}][{\"id\":9}]");
    let warnings = warnings.borrow();
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].starts_with("Rate limited at "));
    assert!(warnings[0].ends_with("posts?per_page=100, retrying once after 1s"));
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[0], requests[1]);
}
#[test]
fn rate_limit_after_the_retry_is_an_error() {
    let (base_url, requests) = serve(vec![
        ("429 Too Many Requests", RETRY_SOON, "[]"),
        ("429 Too Many Requests", RETRY_SOON, "[]"),
    ]);
    let wpjson = client(base_url, false);
    match wpjson.get_records_text(&no_progress).error {
        Some(WPError::Status(_, status)) => assert_eq!(status, StatusCode::TOO_MANY_REQUESTS),
        other => panic!("Expected a status error, got {other:?}"),
    }
    assert_eq!(requests.lock().unwrap().len(), 2);
}
#[test]
fn retry_wait_follows_the_site_within_reason() {
    assert_eq!(retry_wait(None), Some(Duration::from_secs(30)));
    assert_eq!(retry_wait(Some("5")), Some(Duration::from_secs(5)));
    assert_eq!(retry_wait(Some("0")), Some(Duration::from_secs(1)));
    assert_eq!(retry_wait(Some("120")), Some(Duration::from_secs(120)));
    assert_eq!(retry_wait(Some("600")), None);
    let date = "Wed, 21 Oct 2026 07:28:00 GMT";
    assert_eq!(retry_wait(Some(date)), Some(Duration::from_secs(30)));
}
#[test]
fn html_page_is_an_error() {
    let base_url = serve_once("200 OK", "<!doctype html><html>a catch-all page</html>");
    let wpjson = client(base_url, false);
    match wpjson.get_records_text(&no_progress).error {
        Some(e @ WPError::NotRecords(_)) => assert!(e.to_string().contains("not a JSON list")),
        other => panic!("Expected a records error, got {other:?}"),
    }
}
#[test]
fn records_are_recognised_leniently() {
    assert!(looks_like_records("[]"));
    assert!(looks_like_records("\u{feff}[{\"id\":1}]\n"));
    assert!(looks_like_records(
        "<b>Notice</b>: something in php\n[{\"id\":1}]"
    ));
    assert!(!looks_like_records("<!doctype html><html></html>"));
    assert!(!looks_like_records("{\"code\":\"rest_no_route\"}"));
    assert!(!looks_like_records(""));
}
#[test]
fn only_the_first_page_is_requested_by_default() {
    let (base_url, requests) = serve(vec![
        ("200 OK", MORE_PAGES, "[{\"id\":1}]"),
        ("200 OK", ONE_PAGE, "[{\"id\":9}]"),
    ]);
    let wpjson = client(base_url, false);
    let records = wpjson.get_records_text(&no_progress);
    assert!(records.error.is_none());
    assert_eq!(records.data, "[{\"id\":1}][{\"id\":9}]");
    assert_eq!(
        records.notices,
        ["posts: 100 of 250 fetched, use --all for the rest"]
    );
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    assert!(requests[0].contains("/wp-json/wp/v2/posts?per_page=100 "));
    assert!(requests[1].contains("/wp-json/wp/v2/pages?per_page=100 "));
}
#[test]
fn all_follows_the_reported_pages() {
    let (base_url, requests) = serve(vec![
        ("200 OK", TWO_PAGES, "[{\"u\":\"https:\\/\\/a.b\"}]"),
        ("200 OK", TWO_PAGES, "[{\"id\":2}]"),
        ("200 OK", ONE_PAGE, "[{\"id\":9}]"),
    ]);
    let wpjson = client(base_url, true);
    let records = wpjson.get_records_text(&no_progress);
    assert!(records.error.is_none());
    assert!(records.notices.is_empty());
    assert_eq!(
        records.data,
        "[{\"u\":\"https:\\/\\/a.b\"},{\"id\":2}][{\"id\":9}]"
    );
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 3);
    assert!(requests[1].contains("/wp-json/wp/v2/posts?per_page=100&page=2 "));
}
#[test]
fn all_keeps_what_came_before_a_failed_page() {
    let (base_url, requests) = serve(vec![
        ("200 OK", MORE_PAGES, "[{\"id\":1}]"),
        ("429 Too Many Requests", RETRY_AFTER_TOO_LONG, "[]"),
    ]);
    let wpjson = client(base_url, true);
    let records = wpjson.get_records_text(&no_progress);
    assert_eq!(records.data, "[{\"id\":1}]");
    match records.error {
        Some(WPError::Status(url, status)) => {
            assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
            assert!(url.ends_with("&page=2"));
        }
        other => panic!("Expected a status error, got {other:?}"),
    }
    assert_eq!(
        requests.lock().unwrap().len(),
        2,
        "nothing should be requested after the failed page"
    );
}
#[test]
fn all_stops_at_the_first_page_without_a_total() {
    let (base_url, requests) = serve(vec![
        ("200 OK", "", "[{\"id\":1}]"),
        ("200 OK", "", "[{\"id\":9}]"),
    ]);
    let wpjson = client(base_url, true);
    let records = wpjson.get_records_text(&no_progress);
    assert!(records.error.is_none());
    assert_eq!(records.data, "[{\"id\":1}][{\"id\":9}]");
    assert_eq!(records.notices.len(), 2);
    assert!(records.notices[0].starts_with("posts: the site did not report a total"));
    assert!(records.notices[1].starts_with("pages: the site did not report a total"));
    assert_eq!(requests.lock().unwrap().len(), 2);
}
#[test]
fn all_collects_documents_from_every_page() {
    let (base_url, requests) = serve(vec![
        (
            "200 OK",
            TWO_PAGES,
            "[{\"guid\":{\"rendered\":\"https:\\/\\/a.b\\/second.pdf\"}}]",
        ),
        (
            "200 OK",
            TWO_PAGES,
            "[{\"guid\":{\"rendered\":\"https:\\/\\/a.b\\/first.pdf\"}}]",
        ),
    ]);
    let wpjson = client(base_url, true);
    let documents = wpjson.get_documents_list(&no_progress);
    assert!(documents.error.is_none());
    assert!(documents.notices.is_empty());
    assert_eq!(
        documents.data,
        ["https://a.b/first.pdf", "https://a.b/second.pdf"]
    );
    let requests = requests.lock().unwrap();
    assert!(requests[0].contains("media_type=application "));
    assert!(requests[1].contains("media_type=application&page=2 "));
}
#[test]
fn lists_are_merged_as_text() {
    let pages = [
        String::from("[{\"u\":\"https:\\/\\/a.b\"}]"),
        String::from(" []\n"),
        String::from("[{\"id\":2}]"),
    ];
    assert_eq!(
        merge_lists(&pages),
        "[{\"u\":\"https:\\/\\/a.b\"},{\"id\":2}]"
    );
    assert_eq!(merge_lists(&pages[..1]), pages[0]);
    assert_eq!(merge_lists(&[]), "");
    let noisy = [String::from("Notice [1]"), String::from("[2]")];
    assert_eq!(merge_lists(&noisy), "Notice [1][2]");
}
#[test]
fn saved_files_are_read_instead_of_requested() {
    let dir = TestDir::new();
    fs::write(dir.path().join("posts.json"), "[{\"id\":5}]").unwrap();
    let (base_url, requests) = serve(vec![("200 OK", ONE_PAGE, "[{\"id\":9}]")]);
    let wpjson = WPClient::new(base_url, false, false).with_files_dir(dir.path());
    let records = wpjson.get_records_text(&no_progress);
    assert!(records.error.is_none());
    assert_eq!(records.data, "[{\"id\":5}][{\"id\":9}]");
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 1);
    assert!(requests[0].contains("/wp-json/wp/v2/pages?per_page=100 "));
}
#[test]
fn download_saves_each_response_to_its_own_file() {
    let dir = TestDir::new();
    let (base_url, _) = serve(vec![
        ("200 OK", TWO_PAGES, "[{\"id\":1}]"),
        ("200 OK", TWO_PAGES, "[{\"id\":2}]"),
        ("200 OK", ONE_PAGE, "[{\"id\":9}]"),
    ]);
    let wpjson = WPClient::new(base_url, true, true).with_files_dir(dir.path());
    assert!(wpjson.get_records_text(&no_progress).error.is_none());
    let saved = |name: &str| fs::read_to_string(dir.path().join(name)).unwrap();
    assert_eq!(saved("posts.json"), "[{\"id\":1},{\"id\":2}]");
    assert_eq!(saved("pages.json"), "[{\"id\":9}]");
}
