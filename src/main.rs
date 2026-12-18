use loading::{Loading, Spinner};
use std::io::{stderr, IsTerminal};
use std::process::exit;

mod cli;
use cli::Output::*;
mod wpclient;
use wpclient::WPClient;
mod extract;
use extract::Extract;
mod files;
mod test_data;
mod tests;

#[allow(unused_imports)]
use crate::test_data::*;

fn main() {
    let options = cli::options();
    let base_url = options.url;
    let download_requests = options.download;
    let wpjson = WPClient::new(base_url.clone(), download_requests);
    // progress goes to stderr, and only to a terminal, so stdout stays clean for pipes
    let loading = stderr().is_terminal().then(|| {
        let loading = Loading::with_stderr(Spinner::default());
        loading.text("loading    ");
        loading
    });
    let records_text = wpjson.get_records_text();
    if let Some(loading) = loading {
        loading.end();
    }
    let json_text = match records_text {
        Ok(o) => o,
        Err(e) => {
            match e.url() {
                Some(s) => {
                    eprintln!("Error connecting to {}", s);
                }
                None => {
                    eprintln!("Error downloading content");
                }
            };
            exit(1);
        }
    };
    let extract = Extract::new(json_text, base_url.clone());
    if [Links, All].contains(&options.output) {
        let url_list = extract.url_list();
        cli::pipe_list_out(url_list);
    }
    if [Emails, All].contains(&options.output) {
        let email_list = extract.email_list();
        cli::pipe_list_out(email_list);
    }
    if [Documents, All].contains(&options.output) {
        match wpjson.get_documents_list(){
            Ok(documents_list) => cli::pipe_list_out(documents_list),
            Err(_) => ()
        }
    }
}
