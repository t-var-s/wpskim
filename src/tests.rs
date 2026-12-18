#[cfg(test)]
mod tests {
    use crate::test_data::JSON_TEXT;
    use crate::wpclient::{looks_like_records, WPError};
    use crate::Extract;
    use crate::WPClient;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    // answers a single request with a canned response and returns its base URL
    fn serve_once(status_line: &'static str, body: &'static str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base_url = format!("http://{}", listener.local_addr().unwrap());
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut buffer = [0; 1024];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                match stream.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => request.extend_from_slice(&buffer[..n]),
                }
            }
            let response = format!(
                "HTTP/1.1 {status_line}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
        });
        base_url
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
    fn unreachable_url() {
        let base_url = String::from("https://w6pmcxbvbsyekqw6pmcx7jxckk.com");
        let wpjson = WPClient::new(base_url.clone(), false);
        match wpjson.get_records_text() {
            Ok(_) => panic!("Ok result for non-existing URL"),
            Err(WPError::Request(e)) => {
                match e.url() {
                    Some(s) => {
                        assert!(s.to_string().contains(&base_url));
                    }
                    None => {
                        panic!("Found no URL to output for error")
                    }
                };
            }
            Err(e) => panic!("Unexpected error: {e}"),
        }
    }
    #[test]
    fn not_found_is_an_error() {
        let base_url = serve_once("404 Not Found", "<html>nothing here</html>");
        let wpjson = WPClient::new(base_url.clone(), false);
        match wpjson.get_records_text() {
            Err(e @ WPError::Status(..)) => {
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
        let base_url = serve_once("429 Too Many Requests", "[]");
        let wpjson = WPClient::new(base_url, false);
        match wpjson.get_records_text() {
            Err(e @ WPError::Status(..)) => assert!(e.to_string().starts_with("Rate limited at ")),
            other => panic!("Expected a status error, got {other:?}"),
        }
    }
    #[test]
    fn html_page_is_an_error() {
        let base_url = serve_once("200 OK", "<!doctype html><html>a catch-all page</html>");
        let wpjson = WPClient::new(base_url, false);
        match wpjson.get_records_text() {
            Err(e @ WPError::NotRecords(_)) => assert!(e.to_string().contains("not a JSON list")),
            other => panic!("Expected a records error, got {other:?}"),
        }
    }
    #[test]
    fn records_are_recognised_leniently() {
        assert!(looks_like_records("[]"));
        assert!(looks_like_records("\u{feff}[{\"id\":1}]\n"));
        assert!(looks_like_records("<b>Notice</b>: something in php\n[{\"id\":1}]"));
        assert!(!looks_like_records("<!doctype html><html></html>"));
        assert!(!looks_like_records("{\"code\":\"rest_no_route\"}"));
        assert!(!looks_like_records(""));
    }
}
