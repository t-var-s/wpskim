# wpskim
A CLI tool that retrieves external links, e-mails and documents from a WordPress site by gettings its pages, posts and media from its default REST API. 

![wpskim](https://github.com/user-attachments/assets/38d35236-8bae-42a1-a36b-a3dd18b3aa88)


## Basic use example:

`wpskim https://wordpress.org`

Outputs an ordered list of links, e-mails and documents found in all visible pages, posts and media of wordpress.org, excluding those links that refer to wordpress.org itself. This list can be piped into other shell commands.


Links to the site itself are left out whether they use http or https, and so are the copies of its images that Jetpack serves from wp.com. E-mails are listed in lowercase.

Only results are written to standard output. Progress and error messages go to standard error, and the exit code is non-zero when the site cannot be read, for example when it is not a WordPress site, its REST API is disabled or it is rate limiting requests.


## Examples for other options:

All options can be found by using `wpskim -h`

You can list only links with `wpskim links -u https://wordpress.org`

Only what a list needs is requested, so `wpskim documents -u https://wordpress.org` asks for the documents without requesting posts and pages.

You can download `pages.json`, `posts.json` and `documents.json` files with `wpskim -d -u https://wordpress.org`

If you run `wpskim` in a folder that contains these files, it wll instead read from them instead of making the corresponding requests.  

To keep requests to a minimum, only the first 100 posts, pages and documents are requested, one request for each. When a site has more, a message on standard error says how many. You can get all of them with `wpskim --all -u https://wordpress.org`, which makes one request per 100 items with a short pause between them. If one of those requests fails, what was retrieved until then is still printed and the exit code is non-zero.

When a site answers that it is being asked too often, `wpskim` says so on standard error, waits and tries that request once more. The wait is the one the site asks for, up to two minutes, or 30 seconds when it does not say.

The `--all` option depends on the X-WP-TotalPages header that WordPress sends with its responses. If a site or a proxy in front of it removes that header, only the first 100 of each are retrieved and a message on standard error says so.

Files saved with `-d` hold what was requested at the time, so files saved without `--all` are read as they are, even if you add `--all` later.


## Released Builds

```
brew tap t-var-s/tap
brew install wpskim
```

## Cargo build it

It's an easy workflow if you want to build this tool for yourself. Get started by following [here](https://www.rust-lang.org/learn/get-started) the instructions to get rustup. This will install cargo in your system. Clone this repository and check that everything is working with `cargo build`, `cargo run https://wordpress.org` and `cargo test`. To build a binary you can use, the command is `cargo build --release` and you will find it in the `/target/release/` folder.
