use loading::{Loading, Spinner};
use std::io::{stderr, IsTerminal};
use std::process::exit;

mod cli;
use cli::Output::*;
mod wpclient;
use wpclient::{Report, WPClient};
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
    let wpjson = WPClient::new(base_url.clone(), download_requests, options.all);
    let wants_records = [Links, Emails, All].contains(&options.output);
    let wants_documents = [Documents, All].contains(&options.output);
    // progress goes to stderr, and only to a terminal, so stdout stays clean for pipes
    let loading = stderr().is_terminal().then(|| {
        let loading = Loading::with_stderr(Spinner::default());
        loading.text("loading    ");
        loading
    });
    let report = |report: Report| match (report, &loading) {
        (Report::Step(step), Some(loading)) => loading.text(format!("loading {step}    ")),
        (Report::Step(_), None) => {}
        (Report::Warning(warning), Some(loading)) => loading.warn(warning),
        (Report::Warning(warning), None) => eprintln!("{warning}"),
    };
    let mut notices = Vec::new();
    let mut error = None;
    let mut json_text = String::new();
    let mut documents_list = Vec::new();
    if wants_records {
        let records = wpjson.get_records_text(&report);
        json_text = records.data;
        notices.extend(records.notices);
        error = records.error;
    }
    // a failed request ends the run, so nothing more is requested after one
    if wants_documents && error.is_none() {
        let documents = wpjson.get_documents_list(&report);
        documents_list = documents.data;
        notices.extend(documents.notices);
        error = documents.error;
    }
    if let Some(loading) = loading {
        loading.end();
    }
    for notice in notices {
        eprintln!("{notice}");
    }
    // whatever was retrieved is still printed when a later request failed
    let extract = Extract::new(json_text, base_url.clone());
    if [Links, All].contains(&options.output) {
        let url_list = extract.url_list();
        cli::pipe_list_out(url_list);
    }
    if [Emails, All].contains(&options.output) {
        let email_list = extract.email_list();
        cli::pipe_list_out(email_list);
    }
    if wants_documents {
        cli::pipe_list_out(documents_list);
    }
    if let Some(e) = error {
        eprintln!("{e}");
        exit(1);
    }
}
