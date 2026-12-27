use std::collections::BTreeSet;
use std::path::Path;

fn read(relative: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(relative))
        .unwrap_or_else(|e| panic!("reading {relative}: {e}"))
}

fn served_routes() -> BTreeSet<(String, String)> {
    let source = read("src/interfaces/http/routes.rs");
    let (post_part, get_part) = source
        .split_once("\nfn get(")
        .expect("routes.rs no longer splits POST routes from GET routes this way");
    let routes_in = |part: &str, method: &str| -> Vec<(String, String)> {
        part.split("\"/api/")
            .skip(1)
            .filter_map(|after| after.split_once('"'))
            .map(|(rest, _)| rest)
            .filter(|rest| !rest.is_empty())
            .map(|rest| (method.to_string(), format!("/api/{rest}")))
            .collect()
    };
    routes_in(post_part, "post")
        .into_iter()
        .chain(routes_in(get_part, "get"))
        .collect()
}

fn documented_routes(spec: &str) -> BTreeSet<(String, String)> {
    let mut routes = BTreeSet::new();
    let mut current_path: Option<String> = None;
    for line in spec.lines() {
        if let Some(path) = line
            .strip_prefix("  /")
            .and_then(|rest| rest.strip_suffix(':'))
        {
            current_path = Some(format!("/{path}"));
        } else if !line.starts_with("  ") && !line.is_empty() {
            current_path = None;
        } else if let (Some(path), Some(method)) = (
            &current_path,
            line.strip_prefix("    ")
                .and_then(|rest| rest.strip_suffix(':')),
        ) {
            if ["get", "post", "put", "patch", "delete"].contains(&method) {
                routes.insert((method.to_string(), path.clone()));
            }
        }
    }
    routes
}

#[test]
fn the_api_reference_documents_exactly_the_routes_the_dashboard_serves() {
    let served = served_routes();
    let documented = documented_routes(&read("fern/openapi/dashboard.yml"));
    assert!(served.len() > 20, "found only {served:?} in routes.rs");
    let undocumented: Vec<_> = served.difference(&documented).collect();
    let unserved: Vec<_> = documented.difference(&served).collect();
    assert!(
        undocumented.is_empty() && unserved.is_empty(),
        "fern/openapi/dashboard.yml is out of step with src/interfaces/http/routes.rs\n\
         served but not documented: {undocumented:?}\n\
         documented but not served: {unserved:?}"
    );
}

#[test]
fn the_api_reference_carries_the_crate_version() {
    let spec = read("fern/openapi/dashboard.yml");
    let version = spec
        .lines()
        .find_map(|line| line.strip_prefix("  version: "))
        .expect("fern/openapi/dashboard.yml has no info.version");
    assert_eq!(
        version.trim(),
        env!("CARGO_PKG_VERSION"),
        "bump info.version in fern/openapi/dashboard.yml with Cargo.toml"
    );
}

fn operation_descriptions(spec: &str) -> Vec<(String, String)> {
    let lines: Vec<&str> = spec.lines().collect();
    let mut found = Vec::new();
    let mut operation = String::new();
    for (i, line) in lines.iter().enumerate() {
        if let Some(id) = line.strip_prefix("      operationId: ") {
            operation = id.trim().to_string();
        }
        let follows_summary = i > 0 && lines[i - 1].starts_with("      summary: ");
        if *line != "      description: |" || !follows_summary {
            continue;
        }
        let mut body: Vec<&str> = lines[i + 1..]
            .iter()
            .take_while(|l| l.is_empty() || l.starts_with("        "))
            .map(|l| l.get(8..).unwrap_or(""))
            .collect();
        while body.last() == Some(&"") {
            body.pop();
        }
        found.push((operation.clone(), body.join("\n") + "\n"));
    }
    found
}

fn fern_meta_description(description: &str) -> String {
    const MAX: usize = 160;
    let stripped: String = description
        .chars()
        .filter(|c| !"*_`#[]".contains(*c))
        .collect();
    let stripped = stripped.trim();
    let mut ellipsis = false;
    let truncated: String = if stripped.chars().count() <= MAX {
        stripped.to_string()
    } else {
        let window: String = stripped.chars().take(MAX).collect();
        match window.rfind('\n').filter(|&at| at > 0) {
            Some(at) => window[..at].to_string(),
            None => match window.rfind(['.', '!', '?']) {
                Some(at) => window[..=at].to_string(),
                None => {
                    ellipsis = true;
                    match window.rfind(' ').filter(|&at| at > 0) {
                        Some(at) => window[..at].to_string(),
                        None => window,
                    }
                }
            },
        }
    };
    let collapsed = truncated.split_whitespace().collect::<Vec<_>>().join(" ");
    if ellipsis {
        collapsed + "…"
    } else {
        collapsed
    }
}

#[test]
fn every_api_page_gets_a_whole_sentence_meta_description_of_120_to_160_characters() {
    let spec = read("fern/openapi/dashboard.yml");
    let descriptions = operation_descriptions(&spec);
    assert_eq!(
        descriptions.len(),
        documented_routes(&spec).len(),
        "every operation needs a `summary:` line followed by `description: |`"
    );
    let bad: Vec<String> = descriptions
        .iter()
        .map(|(operation, description)| (operation, fern_meta_description(description)))
        .filter(|(_, meta)| {
            !(120..=160).contains(&meta.chars().count()) || !meta.ends_with(['.', '!', '?'])
        })
        .map(|(operation, meta)| format!("{operation} ({} chars): {meta}", meta.chars().count()))
        .collect();
    assert!(
        bad.is_empty(),
        "Fern makes each API page's meta description from the operation description: it drops \
         *_`#[] and, past 160 characters, cuts at the last line break within the first 160. \
         Open each description with whole sentences of 120-160 characters that end on a line \
         break.\n{}",
        bad.join("\n")
    );
}
