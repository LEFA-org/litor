//! Against a real LEFA, when one is named:
//!
//! ```sh
//! LEFA_URL=http://localhost:3000 LEFA_TOKEN=lefa_… cargo test -p litor_lefa --test live -- --nocapture
//! ```
//!
//! Skipped (and passing) when either variable is unset, so the suite runs
//! anywhere. Read-only: `GET /me` and `GET /projects`.

#[test]
fn a_real_lefa_says_who_we_are_and_lists_projects() {
    let (Ok(url), Ok(token)) = (std::env::var("LEFA_URL"), std::env::var("LEFA_TOKEN")) else {
        eprintln!("skipped: set LEFA_URL and LEFA_TOKEN to talk to a real LEFA");
        return;
    };
    let client = litor_lefa::Client::new(url, Some(token));
    let me = client.me().expect("GET /me");
    eprintln!("signed in as @{} ({}) with token '{}'", me.user.handle, me.user.display_name, me.token.name);
    let projects = client.projects().expect("GET /projects");
    eprintln!("{} projects", projects.len());
    for p in projects.iter().take(10) {
        eprintln!(
            "  {}  {:?}  {}  latest {:?}",
            p.id,
            p.status,
            p.title,
            p.latest_revision.as_ref().map(|r| r.number)
        );
    }
}
