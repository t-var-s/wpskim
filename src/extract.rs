use regex::{Captures, Regex};
use std::collections::HashSet;
use url::Url;

// file endings that look like a domain after an @, as in logo@2x.png
const ASSET_ENDINGS: [&str; 11] = [
    "png", "jpg", "jpeg", "gif", "webp", "svg", "avif", "ico", "bmp", "css", "js",
];

// turns JSON string escapes and HTML entities into the characters they stand for,
// so that links and e-mails are read as a browser would show them
fn decode(text: &str) -> String {
    let escape_regex = Regex::new(r"(?s)\\(u[0-9a-fA-F]{4}|.)").unwrap();
    let unescaped = escape_regex.replace_all(text, |cap: &Captures| {
        let escape = &cap[1];
        let decoded = match escape {
            "n" => '\n',
            "r" => '\r',
            "t" => '\t',
            "b" | "f" => ' ',
            _ if escape.len() == 5 => u32::from_str_radix(&escape[1..], 16)
                .ok()
                .and_then(char::from_u32)
                .unwrap_or(' '),
            _ => return escape.to_string(),
        };
        decoded.to_string()
    });
    let entity_regex =
        Regex::new(r"&(#[0-9]{1,7}|#[xX][0-9a-fA-F]{1,6}|amp|quot|apos|lt|gt|nbsp);").unwrap();
    let decoded = entity_regex.replace_all(&unescaped, |cap: &Captures| {
        let entity = &cap[1];
        let decoded = match entity {
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "nbsp" => Some(' '),
            _ => {
                let number = match entity[1..].strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16),
                    None => entity[1..].parse::<u32>(),
                };
                number.ok().and_then(char::from_u32)
            }
        };
        match decoded {
            Some(character) => character.to_string(),
            None => cap[0].to_string(),
        }
    });
    decoded.into_owned()
}

pub struct Extract {
    text: String,
    excluded_url: String,
}
impl Extract {
    pub fn new(text: String, excluded_url: String) -> Extract {
        Extract {
            text: decode(&text),
            excluded_url,
        }
    }
    // the site's own links, whether they use http or https,
    // and the copies of its images that Jetpack serves from wp.com
    fn own_urls(&self) -> Vec<String> {
        let own_url = match self.excluded_url.split_once("://") {
            Some((_scheme, rest)) => rest,
            None => return vec![self.excluded_url.clone()],
        };
        let mut own_urls = vec![format!("://{own_url}")];
        for server in 0..=3 {
            own_urls.push(format!("://i{server}.wp.com/{own_url}"));
        }
        own_urls
    }
    pub fn url_list(&self) -> Vec<String> {
        let mut url_set = HashSet::new();
        // a link ends at a space, quote, {, < or ; and at the “ ” … of running text
        let url_regex = Regex::new(r#"(https?://[^\s"'{<;\u{201c}\u{201d}\u{2026}]+)"#)
            .expect("failing at regexing");
        let own_urls = self.own_urls();
        for cap in url_regex.captures_iter(&self.text) {
            let url = cap[1].to_string();
            if own_urls.iter().any(|own_url| url.contains(own_url)) || url == "https://api.w.org/"
            {
                continue;
            }
            url_set.insert(url);
        }
        let mut url_list: Vec<String> = Vec::new();
        for u in url_set.into_iter() {
            match Url::parse(&u) {
                Err(_) => {}
                Ok(_) => {
                    url_list.push(u);
                }
            }
        }
        url_list.sort();
        url_list
    }
    pub fn email_list(&self) -> Vec<String> {
        let mut email_set = HashSet::new();
        let email_regex =
            Regex::new(r"(?i)[a-z0-9._%+-]+@[a-z0-9.-]+\.([a-z]{2,})").unwrap();
        for cap in email_regex.captures_iter(&self.text) {
            if ASSET_ENDINGS.contains(&cap[1].to_lowercase().as_str()) {
                continue;
            }
            // the same address is often written with different capitals
            email_set.insert(cap[0].to_lowercase());
        }
        let mut email_list = Vec::from_iter(email_set.into_iter());
        email_list.sort();
        email_list
    }
}
