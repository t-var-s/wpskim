// runs the wpskim binary against a local server, each time in an empty directory of its own
mod support;

use std::process::{Command, Output};
use support::*;

const POSTS: &str = r#"[{"content":{"rendered":"<a href=\"https:\/\/other.example\/a\">a<\/a> Write to Info@Other.example"}}]"#;
const PAGES: &str = r#"[{"content":{"rendered":"see https:\/\/other.example\/b"}}]"#;
const MEDIA: &str = r#"[{"guid":{"rendered":"https:\/\/other.example\/a.pdf"}}]"#;
const EVERYTHING: &str =
    "https://other.example/a\nhttps://other.example/b\ninfo@other.example\nhttps://other.example/a.pdf\n";

fn wpskim(dir: &TestDir, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_wpskim"))
        .args(args)
        .current_dir(dir.path())
        .output()
        .unwrap()
}
fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).to_string()
}
fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}
fn site() -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    serve(vec![
        ("200 OK", ONE_PAGE, POSTS),
        ("200 OK", ONE_PAGE, PAGES),
        ("200 OK", ONE_PAGE, MEDIA),
    ])
}

#[test]
fn a_url_alone_lists_links_then_emails_then_documents() {
    let dir = TestDir::new();
    let (base_url, requests) = site();
    let output = wpskim(&dir, &[&base_url]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stdout(&output), EVERYTHING);
    assert_eq!(stderr(&output), "");
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 3);
    assert!(requests[0].contains("/wp-json/wp/v2/posts?per_page=100 "));
    assert!(requests[1].contains("/wp-json/wp/v2/pages?per_page=100 "));
    assert!(requests[2].contains("/wp-json/wp/v2/media?per_page=100&media_type=application "));
}
#[test]
fn each_list_requests_only_what_it_needs() {
    let cases = [
        (
            "links",
            "https://other.example/a\nhttps://other.example/b\n",
            2,
        ),
        ("emails", "info@other.example\n", 2),
        ("documents", "https://other.example/a.pdf\n", 1),
    ];
    for (list, expected, request_count) in cases {
        let dir = TestDir::new();
        let (base_url, requests) = match list {
            "documents" => serve(vec![("200 OK", ONE_PAGE, MEDIA)]),
            _ => serve(vec![
                ("200 OK", ONE_PAGE, POSTS),
                ("200 OK", ONE_PAGE, PAGES),
            ]),
        };
        let output = wpskim(&dir, &[list, "-u", &base_url]);
        assert_eq!(output.status.code(), Some(0), "{list}");
        assert_eq!(stdout(&output), expected, "{list}");
        assert_eq!(requests.lock().unwrap().len(), request_count, "{list}");
    }
}
#[test]
fn a_site_that_cannot_be_read_is_an_error_on_stderr() {
    let dir = TestDir::new();
    let (base_url, requests) = serve(vec![("404 Not Found", "", "<html>nothing here</html>")]);
    let output = wpskim(&dir, &[&base_url]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stdout(&output), "");
    assert!(stderr(&output).starts_with(&format!("No WordPress REST API found at {base_url}")));
    assert_eq!(
        requests.lock().unwrap().len(),
        1,
        "nothing should be requested after the site could not be read"
    );
}
#[test]
fn a_site_that_cannot_be_reached_is_an_error() {
    let dir = TestDir::new();
    let output = wpskim(&dir, &[&closed_port_url()]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stdout(&output), "");
    assert!(stderr(&output).starts_with("Error connecting to "));
}
#[test]
fn an_invalid_url_is_an_error() {
    let dir = TestDir::new();
    let output = wpskim(&dir, &["-u", "not a url"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stdout(&output), "");
    assert_eq!(stderr(&output), "Error parsing invalid URL\n");
}
#[test]
fn truncated_results_are_noticed_on_stderr() {
    let dir = TestDir::new();
    let (base_url, _) = serve(vec![
        ("200 OK", MORE_PAGES, POSTS),
        ("200 OK", ONE_PAGE, PAGES),
        ("200 OK", ONE_PAGE, MEDIA),
    ]);
    let output = wpskim(&dir, &["-u", &base_url]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stdout(&output), EVERYTHING);
    assert_eq!(
        stderr(&output),
        "posts: 100 of 250 fetched, use --all for the rest\n"
    );
}
#[test]
fn what_came_before_a_failed_page_is_still_printed() {
    let dir = TestDir::new();
    let (base_url, _) = serve(vec![
        ("200 OK", MORE_PAGES, POSTS),
        ("429 Too Many Requests", RETRY_AFTER_TOO_LONG, "[]"),
    ]);
    let output = wpskim(&dir, &["--all", "-u", &base_url]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        stdout(&output),
        "https://other.example/a\ninfo@other.example\n"
    );
    assert!(stderr(&output).starts_with(&format!("Rate limited at {base_url}")));
}
#[test]
fn downloaded_files_are_read_by_later_runs() {
    let dir = TestDir::new();
    let (base_url, _) = site();
    let output = wpskim(&dir, &["-d", "-u", &base_url]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stdout(&output), EVERYTHING);
    for name in ["posts.json", "pages.json", "documents.json"] {
        assert!(dir.path().join(name).is_file(), "{name} was not saved");
    }
    // nothing listens at this URL, so the same results can only come from the saved files
    let output = wpskim(&dir, &["-u", &closed_port_url()]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stdout(&output), EVERYTHING);
    assert_eq!(stderr(&output), "");
}
