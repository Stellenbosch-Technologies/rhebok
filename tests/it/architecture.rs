use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

const HOMES: &[(&str, &str)] = &[
    ("main.rs", "interfaces"),
    ("mcp.rs", "interfaces"),
    ("hook.rs", "interfaces"),
    ("dashboard/http.rs", "interfaces"),
    ("dashboard/mod.rs", "interfaces"),
    ("lib.rs", "composition"),
    ("dashboard/core/memories.rs", "memory"),
    ("dashboard/core/memory_write.rs", "memory"),
    ("dashboard/core/search.rs", "retrieval"),
    ("dashboard/core/document.rs", "retrieval"),
    ("dashboard/core/index.rs", "corpus"),
    ("dashboard/core/ignore.rs", "corpus"),
    ("dashboard/core/agents.rs", "agents"),
    ("dashboard/core/config.rs", "settings"),
    ("dashboard/core/embed.rs", "installation"),
    ("dashboard/core/update.rs", "installation"),
    ("dashboard/core/version.rs", "installation"),
    ("dashboard/core/stats.rs", "diagnostics"),
    ("dashboard/core/graph.rs", "diagnostics"),
    ("dashboard/core/install.rs", "diagnostics"),
    ("dashboard/core/mod.rs", "shared/domain"),
    ("index.rs", "corpus"),
    ("chunk.rs", "corpus"),
    ("entities/", "corpus"),
    ("loaders/", "corpus"),
    ("usage.rs", "corpus"),
    ("enrich.rs", "corpus"),
    ("retrieve/", "retrieval"),
    ("context.rs", "retrieval"),
    ("budget.rs", "retrieval"),
    ("memory.rs", "memory"),
    ("project.rs", "projects"),
    ("embed/", "embedding"),
    ("local/", "embedding"),
    ("onnx.rs", "embedding"),
    ("setup/agents/", "agents"),
    ("setup/claude.rs", "agents"),
    ("setup/plugin.rs", "agents"),
    ("setup/lmstudio_plugin.rs", "agents"),
    ("prehook.rs", "agents"),
    ("setup/", "installation"),
    ("update/", "installation"),
    ("restart.rs", "installation"),
    ("config/mod.rs", "shared/domain"),
    ("config/", "settings"),
    ("backup/", "backup"),
    ("status.rs", "diagnostics"),
    ("doctor.rs", "diagnostics"),
    ("bench.rs", "evaluation"),
    ("bench/", "evaluation"),
    ("golden.rs", "evaluation"),
    ("audit.rs", "evaluation"),
    ("composition.rs", "composition"),
    ("contexts/mod.rs", "composition"),
    ("shared/mod.rs", "composition"),
    ("shared/domain/", "shared/domain"),
    ("shared/infrastructure/", "shared/infrastructure"),
    ("interfaces/", "interfaces"),
];

const ALLOWED: &[(&str, &[&str])] = &[
    ("embedding", &[]),
    ("agents", &[]),
    ("corpus", &["embedding"]),
    ("projects", &["embedding"]),
    ("settings", &["embedding"]),
    ("memory", &["embedding", "projects", "corpus"]),
    ("backup", &["memory"]),
    (
        "retrieval",
        &["embedding", "agents", "projects", "corpus", "memory"],
    ),
    (
        "evaluation",
        &["embedding", "projects", "memory", "retrieval"],
    ),
    (
        "installation",
        &[
            "embedding",
            "agents",
            "corpus",
            "settings",
            "memory",
            "backup",
        ],
    ),
    (
        "diagnostics",
        &[
            "embedding",
            "agents",
            "projects",
            "corpus",
            "settings",
            "memory",
            "backup",
            "evaluation",
            "installation",
        ],
    ),
];

fn uses_of(context: &str) -> Option<&'static [&'static str]> {
    ALLOWED
        .iter()
        .find(|(name, _)| *name == context)
        .map(|(_, uses)| *uses)
}

fn home_of(file: &str) -> Option<String> {
    if let Some((context, _)) = file
        .strip_prefix("contexts/")
        .and_then(|rest| rest.split_once('/'))
    {
        return uses_of(context).map(|_| context.to_string());
    }
    HOMES
        .iter()
        .filter(|(place, _)| {
            let folder = place
                .strip_suffix(".rs")
                .unwrap_or(place.trim_end_matches('/'));
            let inside = file
                .strip_prefix(folder)
                .is_some_and(|rest| rest.starts_with('/'));
            file == *place || inside
        })
        .max_by_key(|(place, _)| place.len())
        .map(|(_, home)| home.to_string())
}

fn misplaced(tree: &Tree, old: &[&str]) -> Vec<String> {
    let in_new_structure = |file: &str| {
        file == "composition.rs"
            || ["contexts/", "shared/", "interfaces/"]
                .iter()
                .any(|folder| file.starts_with(folder))
    };
    tree.files()
        .into_iter()
        .filter(|file| {
            home_of(file).is_none() || !(in_new_structure(file) || old.contains(&file.as_str()))
        })
        .collect()
}

fn forbidden(dependency: &Dependency) -> bool {
    let (from, to) = (dependency.from.as_str(), dependency.to.as_str());
    if from == to || to.starts_with("shared/") {
        return false;
    }
    match from {
        "interfaces" => false,
        "composition" => to == "interfaces",
        _ => !uses_of(from).unwrap_or_default().contains(&to),
    }
}

struct Dependency {
    file: String,
    from: String,
    to: String,
    path: String,
    item: String,
}

impl fmt::Display for Dependency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "src/{} -> {}: {}", self.file, self.to, self.item)
    }
}

fn listed(dependencies: &[Dependency]) -> BTreeSet<String> {
    let forbidden: Vec<&Dependency> = dependencies.iter().filter(|d| forbidden(d)).collect();
    forbidden
        .iter()
        .filter(|module| {
            let used_through_it = |d: &&&Dependency| {
                d.file == module.file && d.item.starts_with(&format!("{}::", module.item))
            };
            !forbidden.iter().any(|d| used_through_it(&d))
        })
        .map(|d| d.to_string())
        .collect()
}

struct Tree {
    root: PathBuf,
}

impl Tree {
    fn of(folder: &str) -> Self {
        Self {
            root: Path::new(env!("CARGO_MANIFEST_DIR")).join(folder),
        }
    }

    fn files(&self) -> Vec<String> {
        let mut files = Vec::new();
        let mut folders = vec![self.root.clone()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let relative = path.strip_prefix(&self.root).unwrap();
                    files.push(relative.to_str().unwrap().to_string());
                }
            }
        }
        files.sort();
        files
    }

    fn scan(&self, file: &str) -> Scan {
        let text = std::fs::read_to_string(self.root.join(file)).unwrap();
        let tokens: TokenStream = text
            .parse()
            .unwrap_or_else(|e| panic!("{file} is not Rust: {e}"));
        let module = module_of(file);
        let mut scan = Scan::default();
        scan.collect_imports(tokens.clone(), &module);
        scan.walk(tokens, &module);
        scan
    }

    fn modules(&self) -> Modules {
        let files = self.files().into_iter();
        Modules(
            files
                .filter(|file| file != "main.rs")
                .map(|file| (module_of(&file), file))
                .collect(),
        )
    }

    fn dependencies(&self) -> Vec<Dependency> {
        let modules = self.modules();
        let mut found = Vec::new();
        for file in self.files() {
            let Some(from) = home_of(&file) else { continue };
            for path in self.scan(&file).crate_paths {
                let (module_length, target) = modules.file_of(&path);
                let Some(to) = home_of(target) else {
                    continue;
                };
                found.push(Dependency {
                    file: file.clone(),
                    from: from.clone(),
                    to,
                    item: path[..path.len().min(module_length + 1)].join("::"),
                    path: path.join("::"),
                });
            }
        }
        found
    }
}

struct Modules(BTreeMap<Vec<String>, String>);

impl Modules {
    fn file_of(&self, path: &[String]) -> (usize, &str) {
        (0..=path.len())
            .rev()
            .find_map(|n| self.0.get(&path[..n]).map(|file| (n, file.as_str())))
            .expect("lib.rs answers the empty path")
    }

    fn home_of(&self, path: &[String]) -> Option<String> {
        home_of(self.file_of(path).1)
    }
}

fn module_of(file: &str) -> Vec<String> {
    let mut module: Vec<String> = file
        .trim_end_matches(".rs")
        .split('/')
        .map(str::to_string)
        .collect();
    let crate_root = file == "lib.rs" || file == "main.rs";
    if crate_root || file.ends_with("/mod.rs") {
        module.pop();
    }
    module
}

#[derive(Default)]
struct Scan {
    crate_paths: Vec<Vec<String>>,
    std_paths: Vec<Vec<String>>,
    names: BTreeSet<String>,
    structs: BTreeSet<String>,
    extensions: BTreeSet<String>,
    imports: BTreeMap<String, Vec<String>>,
}

impl Scan {
    fn collect_imports(&mut self, tokens: TokenStream, module: &[String]) {
        let tokens: Vec<TokenTree> = tokens.into_iter().collect();
        let mut i = 0;
        while i < tokens.len() {
            if is_test_only(&tokens[i..]) {
                i = end_of_item(&tokens, i + 2);
                continue;
            }
            if let Some((name, body)) = inline_module(&tokens[i..]) {
                self.collect_imports(body.stream(), &[module, &[name]].concat());
                i += 3;
                continue;
            }
            if let [TokenTree::Ident(keyword), TokenTree::Ident(root), ..] = &tokens[i..] {
                let base = crate_base(&root.to_string(), module);
                if let (true, Some(base)) = (keyword == "use", base) {
                    let mut found = Vec::new();
                    i = expand(&tokens, i + 4, base, &mut found);
                    self.imports
                        .extend(found.into_iter().filter_map(|p| Some((p.name?, p.path))));
                    continue;
                }
            }
            if let TokenTree::Group(group) = &tokens[i] {
                self.collect_imports(group.stream(), module);
            }
            i += 1;
        }
    }

    fn walk(&mut self, tokens: TokenStream, module: &[String]) {
        let tokens: Vec<TokenTree> = tokens.into_iter().collect();
        let mut i = 0;
        while i < tokens.len() {
            if is_test_only(&tokens[i..]) {
                i = end_of_item(&tokens, i + 2);
                continue;
            }
            if let Some((name, body)) = inline_module(&tokens[i..]) {
                let inner = [module, &[name]].concat();
                self.walk(body.stream(), &inner);
                i += 3;
                continue;
            }
            if is_restricted_visibility(&tokens[i..]) {
                i += 2;
                continue;
            }
            if let (TokenTree::Ident(root), true) = (&tokens[i], is_path_separator(&tokens, i + 1))
            {
                let root = root.to_string();
                let base = crate_base(&root, module).or_else(|| self.imports.get(&root).cloned());
                let start = match base {
                    Some(base) => Some((base, &mut self.crate_paths)),
                    None if root == "std" => Some((vec![root], &mut self.std_paths)),
                    None => None,
                };
                if let Some((base, paths)) = start {
                    let mut found = Vec::new();
                    i = expand(&tokens, i + 3, base, &mut found);
                    self.names.extend(found.iter().flat_map(|p| p.path.clone()));
                    paths.extend(found.into_iter().map(|p| p.path));
                    continue;
                }
            }
            if let [TokenTree::Ident(keyword), TokenTree::Ident(name), ..] = &tokens[i..] {
                if keyword == "struct" {
                    self.structs.insert(name.to_string());
                }
            }
            if let TokenTree::Ident(name) = &tokens[i] {
                self.names.insert(name.to_string());
                if let (true, Some(TokenTree::Group(call))) =
                    (name == "with_extension", tokens.get(i + 1))
                {
                    self.extensions.extend(first_text(call.stream()));
                }
            }
            if let TokenTree::Group(group) = &tokens[i] {
                self.walk(group.stream(), module);
            }
            i += 1;
        }
    }
}

fn first_text(tokens: TokenStream) -> Option<String> {
    tokens.into_iter().find_map(|token| match token {
        TokenTree::Literal(text) => {
            Some(without_argument_names(text.to_string().trim_matches('"')))
        }
        TokenTree::Group(group) => first_text(group.stream()),
        _ => None,
    })
}

fn without_argument_names(format: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in format.chars() {
        inside = inside && c != '}';
        if !inside {
            out.push(c);
        }
        inside = inside || c == '{';
    }
    out
}

struct FoundPath {
    path: Vec<String>,
    name: Option<String>,
}

fn crate_base(root: &str, module: &[String]) -> Option<Vec<String>> {
    match root {
        "crate" | "rhebok" => Some(Vec::new()),
        "super" => Some(parent(module)),
        "self" => Some(module.to_vec()),
        _ => None,
    }
}

fn parent(module: &[String]) -> Vec<String> {
    module[..module.len().saturating_sub(1)].to_vec()
}

fn is_punct(token: Option<&TokenTree>, wanted: char) -> bool {
    matches!(token, Some(TokenTree::Punct(p)) if p.as_char() == wanted)
}

fn is_path_separator(tokens: &[TokenTree], i: usize) -> bool {
    is_punct(tokens.get(i), ':') && is_punct(tokens.get(i + 1), ':')
}

fn is_test_only(tokens: &[TokenTree]) -> bool {
    let Some(TokenTree::Group(attribute)) = tokens.get(1) else {
        return false;
    };
    let text = attribute.stream().to_string().replace(' ', "");
    is_punct(tokens.first(), '#') && (text == "cfg(test)" || text.starts_with("cfg(all(test,"))
}

fn is_restricted_visibility(tokens: &[TokenTree]) -> bool {
    match tokens {
        [TokenTree::Ident(keyword), TokenTree::Group(scope), ..] if keyword == "pub" => {
            let first = scope.stream().into_iter().next();
            matches!(first, Some(TokenTree::Ident(word)) if word == "in")
        }
        _ => false,
    }
}

fn end_of_item(tokens: &[TokenTree], start: usize) -> usize {
    let first_word = tokens[start..].iter().find_map(|token| match token {
        TokenTree::Ident(word) if word != "pub" => Some(word.to_string()),
        _ => None,
    });
    let is_item = first_word.is_some_and(|word| ITEM_KEYWORDS.contains(&word.as_str()));
    tokens[start..]
        .iter()
        .position(|token| match token {
            TokenTree::Group(group) => group.delimiter() == Delimiter::Brace,
            TokenTree::Punct(p) => p.as_char() == ';' || (p.as_char() == ',' && !is_item),
            _ => false,
        })
        .map_or(tokens.len(), |length| start + length + 1)
}

fn inline_module(tokens: &[TokenTree]) -> Option<(String, &Group)> {
    match tokens {
        [TokenTree::Ident(keyword), TokenTree::Ident(name), TokenTree::Group(body), ..]
            if keyword == "mod" =>
        {
            Some((name.to_string(), body))
        }
        _ => None,
    }
}

fn expand(
    tokens: &[TokenTree],
    start: usize,
    prefix: Vec<String>,
    found: &mut Vec<FoundPath>,
) -> usize {
    let mut path = prefix;
    let mut i = start;
    while let Some(TokenTree::Ident(segment)) = tokens.get(i) {
        match segment.to_string().as_str() {
            "super" => {
                path.pop();
            }
            "self" => {}
            name => path.push(name.to_string()),
        }
        i += 1;
        if !is_path_separator(tokens, i) {
            let (name, length) = match &tokens[i..] {
                [TokenTree::Ident(keyword), TokenTree::Ident(name), ..] if keyword == "as" => {
                    (Some(name.to_string()), 2)
                }
                _ => (path.last().cloned(), 0),
            };
            found.push(FoundPath { path, name });
            return i + length;
        }
        i += 2;
    }
    match tokens.get(i) {
        Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Brace => {
            let members: Vec<TokenTree> = group.stream().into_iter().collect();
            for member in members.split(|token| is_punct(Some(token), ',')) {
                if !member.is_empty() {
                    expand(member, 0, path.clone(), found);
                }
            }
            i + 1
        }
        Some(TokenTree::Punct(p)) if p.as_char() == '*' => {
            found.push(FoundPath { path, name: None });
            i + 1
        }
        _ => {
            found.push(FoundPath { path, name: None });
            i
        }
    }
}

const NAME_OWNERS: &[&str] = &[
    "shared/infrastructure/index_paths.rs",
    "shared/infrastructure/files.rs",
];

const NAMED_ELSEWHERE: &[&str] = &[
    "embed/autostart.rs: ostart.tmp",
    "embed/bulk.rs: ibackend.{}",
    "index.rs: lock",
    "index.rs: lock.{}.{}",
    "index.rs: progress.staged",
    "loaders/links.rs: md",
    "project.rs: json.tmp",
    "setup/install.rs: lock",
    "shared/infrastructure/log_file.rs: log.1",
    "update/mod.rs: lock",
];

fn file_names_built_outside_index_paths(tree: &Tree) -> Vec<String> {
    tree.files()
        .into_iter()
        .filter(|file| !NAME_OWNERS.contains(&file.as_str()))
        .flat_map(|file| {
            let names = tree.scan(&file).extensions;
            names.into_iter().map(move |name| format!("{file}: {name}"))
        })
        .collect()
}

fn written_cypher(tokens: TokenStream) -> Vec<String> {
    let tokens: Vec<TokenTree> = tokens.into_iter().collect();
    let mut found = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        if is_punct(tokens.get(i), '#') {
            i += 2;
            continue;
        }
        match &tokens[i] {
            TokenTree::Group(group) => found.extend(written_cypher(group.stream())),
            TokenTree::Literal(text) => {
                let text = text.to_string();
                let writes = text
                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                    .any(|word| WRITE_WORDS.contains(&word));
                found.extend((writes && text.contains('(')).then_some(text));
            }
            _ => {}
        }
        i += 1;
    }
    found
}

const WRITE_WORDS: &[&str] = &["CREATE", "MERGE", "SET", "DELETE", "DROP", "COPY"];

const ITEM_KEYWORDS: &[&str] = &[
    "async", "const", "enum", "extern", "fn", "impl", "let", "mod", "static", "struct", "trait",
    "type", "union", "unsafe", "use",
];
const LAYERS: &[&str] = &["domain", "application", "infrastructure"];
const IO_CRATES: &[&str] = &["lbug", "usearch", "reqwest", "tokio"];
const IO_MODULES: &[&str] = &["std::fs", "std::net", "std::process"];
const IO_PATHS: &[&str] = &[
    "shared::infrastructure::store",
    "shared::infrastructure::files",
];
const WRITERS: &[&str] = &["Indexer", "IndexLock"];
const WRITER_ENDINGS: &[&str] = &["Writer", "Repository", "_repository"];

fn broken_layers(tree: &Tree) -> Vec<String> {
    let modules = tree.modules();
    let command_handlers: BTreeSet<String> = tree
        .files()
        .iter()
        .filter(|file| file.contains("/application/commands/"))
        .flat_map(|file| tree.scan(file).structs)
        .filter(|name| name.ends_with("Handler"))
        .collect();
    let mut broken = BTreeSet::new();
    for file in tree.files() {
        let scan = tree.scan(&file);
        let mut report = |rule: &str, detail: &str| {
            broken.insert(format!("src/{file}: {rule}: {detail}"));
        };
        let paths: Vec<String> = scan.crate_paths.iter().map(|p| p.join("::")).collect();
        let (owner, layer) = owner_and_layer(&file);

        if layer == "domain" {
            let own = format!("{owner}::domain");
            for (path, parts) in paths.iter().zip(&scan.crate_paths) {
                let shared = modules.home_of(parts).as_deref() == Some("shared/domain");
                if !shared && !is_within(path, &own) {
                    report("domain-io", path);
                }
            }
        }
        if layer == "domain" || layer == "application" {
            let rule = format!("{layer}-io");
            for path in scan.std_paths.iter().map(|p| p.join("::")) {
                if IO_MODULES.iter().any(|module| is_within(&path, module)) {
                    report(&rule, &path);
                }
            }
            for name in IO_CRATES.iter().filter(|name| scan.names.contains(**name)) {
                report(&rule, name);
            }
        }
        if layer == "application" {
            for path in &paths {
                if IO_PATHS.iter().any(|module| is_within(path, module)) {
                    report("application-io", path);
                }
            }
        }
        if layer == "infrastructure" {
            let up = format!("{owner}::application");
            for path in paths.iter().filter(|path| is_within(path, &up)) {
                report("infrastructure-up", path);
            }
        }
        if layer == "application" && file.contains("/application/queries/") {
            for name in &scan.names {
                if WRITERS.contains(&name.as_str())
                    || WRITER_ENDINGS.iter().any(|ending| name.ends_with(ending))
                    || command_handlers.contains(name)
                {
                    report("query-writes", name);
                }
            }
            let commands = format!("{owner}::application::commands");
            for path in paths.iter().filter(|path| is_within(path, &commands)) {
                report("query-writes", path);
            }
        }
        for path in scan.crate_paths.iter().filter(|p| p.len() > 2) {
            let context = format!("{}::{}", path[0], path[1]);
            if path[0] == "contexts" && LAYERS.contains(&path[2].as_str()) && context != owner {
                report("past-the-door", &path.join("::"));
            }
        }
        if !fits_the_structure(&file) {
            report(
                "unknown-folder",
                "not in \"Where new code goes\" in CLAUDE.md",
            );
        }
    }
    broken.into_iter().collect()
}

fn owner_and_layer(file: &str) -> (String, &str) {
    let parts: Vec<&str> = file.split('/').collect();
    match parts.as_slice() {
        ["contexts", context, layer, ..] => (format!("contexts::{context}"), *layer),
        ["shared", layer, ..] => ("shared".to_string(), *layer),
        _ => (String::new(), ""),
    }
}

fn is_within(path: &str, module: &str) -> bool {
    path.strip_prefix(module)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with("::"))
}

fn fits_the_structure(file: &str) -> bool {
    let parts: Vec<&str> = file.split('/').collect();
    match parts.as_slice() {
        ["contexts" | "shared" | "interfaces", "mod.rs"] => true,
        ["contexts", context, inside @ ..] => {
            uses_of(context).is_some()
                && matches!(
                    inside,
                    ["mod.rs"]
                        | ["domain" | "infrastructure", ..]
                        | ["application", "mod.rs"]
                        | ["application", "commands" | "queries", ..]
                )
        }
        ["shared", "domain" | "infrastructure", ..] => true,
        ["interfaces", "cli" | "mcp" | "hook" | "http", ..] => true,
        ["contexts" | "shared" | "interfaces", ..] => false,
        _ => true,
    }
}

struct Fixture {
    folder: tempfile::TempDir,
}

impl Fixture {
    fn new(files: &[(&str, &str)]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        for (file, text) in files {
            let path = folder.path().join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        Self { folder }
    }

    fn tree(&self) -> Tree {
        Tree {
            root: self.folder.path().to_path_buf(),
        }
    }

    fn forbidden(&self) -> Vec<String> {
        listed(&self.tree().dependencies()).into_iter().collect()
    }

    fn forbidden_paths(&self) -> Vec<String> {
        self.tree()
            .dependencies()
            .into_iter()
            .filter(forbidden)
            .map(|d| d.path)
            .collect()
    }
}

#[test]
fn every_source_file_has_a_home() {
    let old: Vec<&str> = include_str!("architecture/old_files.txt").lines().collect();
    let tree = Tree::of("src");
    let files = tree.files();
    let misplaced = misplaced(&tree, &old);
    let gone: Vec<_> = old
        .iter()
        .filter(|old| !files.iter().any(|file| file == *old))
        .collect();
    assert!(
        misplaced.is_empty(),
        "put new code in src/contexts, src/shared or src/interfaces; \
         see \"Where new code goes\" in CLAUDE.md: {misplaced:?}"
    );
    assert!(
        gone.is_empty(),
        "moved, so delete these lines from tests/it/architecture/old_files.txt: {gone:#?}"
    );
}

#[test]
fn a_new_file_in_an_old_place_or_an_unknown_context_is_misplaced() {
    let fixture = Fixture::new(&[
        ("lib.rs", ""),
        ("composition.rs", ""),
        ("helpers.rs", ""),
        ("retrieve/mod.rs", ""),
        ("retrieve/brand_new.rs", ""),
        ("contexts/memory/mod.rs", ""),
        ("contexts/billing/mod.rs", ""),
        ("shared/domain/hit.rs", ""),
        ("interfaces/cli/mod.rs", ""),
    ]);
    assert_eq!(
        misplaced(&fixture.tree(), &["lib.rs", "retrieve/mod.rs"]),
        [
            "contexts/billing/mod.rs",
            "helpers.rs",
            "retrieve/brand_new.rs"
        ]
    );
}

#[test]
fn a_visibility_is_not_a_dependency_but_the_item_after_it_is_scanned() {
    let fixture = Fixture::new(&[
        ("lib.rs", "pub mod contexts;"),
        ("contexts/memory/mod.rs", ""),
        (
            "contexts/corpus/mod.rs",
            "pub(in crate::contexts::memory) fn a() { crate::contexts::memory::InBody }
             pub(in super::memory) struct S(crate::contexts::memory::InField);",
        ),
    ]);
    assert_eq!(
        fixture.forbidden_paths(),
        ["contexts::memory::InBody", "contexts::memory::InField"]
    );
}

#[test]
fn no_context_gains_a_dependency_the_table_does_not_allow() {
    let known: BTreeSet<String> = include_str!("architecture/violations.txt")
        .lines()
        .map(str::to_string)
        .collect();
    let found = listed(&Tree::of("src").dependencies());
    let new: Vec<_> = found.difference(&known).collect();
    let gone: Vec<_> = known.difference(&found).collect();
    assert!(
        new.is_empty(),
        "new forbidden dependencies; see \"Where new code goes\" in CLAUDE.md: {new:#?}"
    );
    assert!(
        gone.is_empty(),
        "fixed, so delete these lines from tests/it/architecture/violations.txt: {gone:#?}"
    );
}

#[test]
fn the_scan_sees_macros_and_groups_and_ignores_tests_comments_and_strings() {
    let fixture = Fixture::new(&[
        ("lib.rs", "pub mod contexts;"),
        ("contexts/mod.rs", "pub mod corpus; pub mod memory;"),
        ("contexts/memory/mod.rs", ""),
        (
            "contexts/corpus/mod.rs",
            r#"
            use crate::contexts::{memory::Grouped};
            fn a() { println!("{}", crate::contexts::memory::InMacro); }
            #[cfg(test)] mod tests { use crate::contexts::memory::InTest; }
            #[cfg(all(test, feature = "backup"))] mod more { use crate::contexts::memory::InTest; }
            // crate::contexts::memory::InComment
            const S: &str = "crate::contexts::memory::InString";
            "#,
        ),
    ]);
    assert_eq!(
        fixture.forbidden_paths(),
        ["contexts::memory::Grouped", "contexts::memory::InMacro"]
    );
}

#[test]
fn a_test_only_field_or_function_hides_nothing_after_it() {
    let fixture = Fixture::new(&[
        ("lib.rs", "pub mod contexts;"),
        ("contexts/memory/mod.rs", ""),
        (
            "contexts/corpus/mod.rs",
            "struct S {
                #[cfg(test)]
                reads: crate::contexts::memory::InTest,
                after_field: crate::contexts::memory::AfterField,
                #[cfg(test)]
                pub more: crate::contexts::memory::InTest,
                after_pub: crate::contexts::memory::AfterPubField,
            }
            enum E { #[cfg(test)] A = 1 << 3, B = crate::contexts::memory::AfterVariant }
            fn m(n: u8) { match n { #[cfg(test)] 0 => a(), _ => crate::contexts::memory::AfterArm } }
            #[cfg(test)]
            fn t<A, B>(a: A) -> Map<A, B> { crate::contexts::memory::InTest }
            fn after() { crate::contexts::memory::AfterFunction }",
        ),
    ]);
    assert_eq!(
        fixture.forbidden_paths(),
        [
            "contexts::memory::AfterField",
            "contexts::memory::AfterPubField",
            "contexts::memory::AfterVariant",
            "contexts::memory::AfterArm",
            "contexts::memory::AfterFunction"
        ]
    );
}

#[test]
fn the_scan_resolves_super_through_files_and_inline_modules() {
    let fixture = Fixture::new(&[
        ("lib.rs", "pub mod contexts;"),
        ("contexts/memory/mod.rs", ""),
        (
            "contexts/corpus/mod.rs",
            "use super::memory::FromModFile;
             mod inline { use super::super::memory::FromInline; }",
        ),
        (
            "contexts/corpus/chunk.rs",
            "use super::super::memory::{self, FromFile};",
        ),
    ]);
    assert_eq!(
        fixture.forbidden_paths(),
        [
            "contexts::memory",
            "contexts::memory::FromFile",
            "contexts::memory::FromModFile",
            "contexts::memory::FromInline",
        ]
    );
}

#[test]
fn nothing_outside_interfaces_uses_interfaces_or_composition() {
    let fixture = Fixture::new(&[
        ("lib.rs", "use crate::interfaces::cli::FromComposition;"),
        ("composition.rs", ""),
        (
            "shared/domain/hit.rs",
            "use crate::contexts::memory::FromShared;",
        ),
        ("interfaces/cli/mod.rs", "use crate::composition::Allowed;"),
        (
            "contexts/memory/mod.rs",
            "use crate::{composition::A, interfaces::cli::B, shared::domain::hit::Allowed};",
        ),
    ]);
    assert_eq!(
        fixture.forbidden_paths(),
        [
            "composition::A",
            "interfaces::cli::B",
            "interfaces::cli::FromComposition",
            "contexts::memory::FromShared",
        ]
    );
}

#[test]
fn a_name_imported_first_and_used_later_is_still_a_dependency() {
    let fixture = Fixture::new(&[
        ("lib.rs", "pub mod contexts; pub mod index; pub mod config;"),
        ("index.rs", ""),
        ("config/mod.rs", ""),
        ("config/edit.rs", ""),
        (
            "contexts/backup/infrastructure/snapshot.rs",
            "use crate::config;
             use crate::index as corpus;
             use crate::index::IndexLock;
             fn a() { config::edit::update(); corpus::reindex_swap(); IndexLock::acquire(); }",
        ),
    ]);
    assert_eq!(
        fixture.forbidden(),
        [
            "src/contexts/backup/infrastructure/snapshot.rs -> corpus: index::IndexLock",
            "src/contexts/backup/infrastructure/snapshot.rs -> corpus: index::reindex_swap",
            "src/contexts/backup/infrastructure/snapshot.rs -> settings: config::edit::update",
        ]
    );
}

#[test]
fn a_dependency_reads_the_same_through_an_import_and_through_a_full_path() {
    let listed = |line: &str| {
        Fixture::new(&[
            ("lib.rs", "pub mod contexts; pub mod index;"),
            ("index.rs", ""),
            ("contexts/backup/infrastructure/snapshot.rs", line),
        ])
        .forbidden()
    };
    let expected = ["src/contexts/backup/infrastructure/snapshot.rs -> corpus: index::IndexLock"];
    assert_eq!(
        listed("fn a() { crate::index::IndexLock::acquire() }"),
        expected
    );
    assert_eq!(
        listed("use crate::index::IndexLock; fn a() { IndexLock::acquire() }"),
        expected
    );
}

#[test]
fn a_new_file_beside_an_old_module_file_can_be_listed_as_old() {
    let fixture = Fixture::new(&[("lib.rs", ""), ("mcp.rs", ""), ("mcp/show_sizes.rs", "")]);
    assert_eq!(
        misplaced(&fixture.tree(), &["lib.rs", "mcp.rs"]),
        ["mcp/show_sizes.rs"]
    );
    assert_eq!(
        misplaced(&fixture.tree(), &["lib.rs", "mcp.rs", "mcp/show_sizes.rs"]),
        Vec::<String>::new()
    );
}

#[test]
fn application_io_is_reported() {
    for (line, detail) in [
        ("use std::fs; fn a() { fs::write(1, 2) }", "std::fs"),
        (
            "fn a() { std::process::Command::new(1) }",
            "std::process::Command::new",
        ),
        ("fn a() { reqwest::blocking::Client::builder() }", "reqwest"),
        (
            "use crate::shared::infrastructure::store::IndexReader;",
            "shared::infrastructure::store::IndexReader",
        ),
        (
            "use crate::shared::infrastructure::files::publish_shadow;",
            "shared::infrastructure::files::publish_shadow",
        ),
    ] {
        let file = "contexts/memory/application/commands/save_memory.rs";
        let found = broken_layers(&well_shaped_with(&[(file, line)]).tree());
        let expected = format!("src/{file}: application-io: {detail}");
        assert!(found.contains(&expected), "{expected} is not in {found:#?}");
    }
}

#[test]
fn a_query_that_runs_a_command_handler_of_any_context_is_reported() {
    let file = "contexts/memory/application/queries/count_memories.rs";
    let fixture = well_shaped_with(&[
        (
            "contexts/corpus/application/commands/index_corpus.rs",
            "pub struct IndexCorpusHandler;",
        ),
        (file, "use crate::contexts::corpus::IndexCorpusHandler;"),
    ]);
    assert_eq!(
        broken_layers(&fixture.tree()),
        [format!("src/{file}: query-writes: IndexCorpusHandler")]
    );
}

#[test]
fn production_code_does_not_use_the_memory_facade() {
    let users: Vec<String> = Tree::of("src")
        .dependencies()
        .iter()
        .filter(|d| d.file != "memory.rs" && is_within(&d.path, "memory"))
        .map(Dependency::to_string)
        .collect();
    assert!(users.is_empty(), "use crate::contexts::memory: {users:#?}");
}

#[test]
fn the_allowed_table_has_no_cycle() {
    let mut placed: Vec<&str> = Vec::new();
    while placed.len() < ALLOWED.len() {
        let next: Vec<&str> = ALLOWED
            .iter()
            .filter(|(context, uses)| {
                !placed.contains(context) && uses.iter().all(|used| placed.contains(used))
            })
            .map(|(context, _)| *context)
            .collect();
        assert!(!next.is_empty(), "cycle among contexts not in {placed:?}");
        placed.extend(next);
    }
}

#[test]
fn a_context_in_the_right_shape_breaks_no_layer_rule() {
    assert_eq!(
        broken_layers(&well_shaped_with(&[]).tree()),
        Vec::<String>::new()
    );
}

#[test]
fn the_source_breaks_no_layer_rule() {
    let broken = broken_layers(&Tree::of("src"));
    assert!(
        broken.is_empty(),
        "see \"Where new code goes\" in CLAUDE.md: {broken:#?}\n\
         domain-io, application-io: file, network, process and database work goes in \
         infrastructure/, and a type the domain needs goes in shared/domain/\n\
         infrastructure-up: infrastructure/ does not use application/\n\
         query-writes: a query only reads; make it a command\n\
         past-the-door: use what the context's mod.rs exports, and export it there if needed\n\
         unknown-folder: use domain/, application/commands/, application/queries/ or \
         infrastructure/"
    );
}

#[test]
fn domain_io_is_reported() {
    for (line, detail) in [
        ("use std::{fmt, fs::read};", "std::fs::read"),
        ("fn a() { std::process::exit(1) }", "std::process::exit"),
        ("use lbug::Connection;", "lbug"),
        (
            "use crate::contexts::memory::infrastructure::memory_reader::Reader;",
            "contexts::memory::infrastructure::memory_reader::Reader",
        ),
        (
            "use crate::shared::infrastructure::clock::now;",
            "shared::infrastructure::clock::now",
        ),
        ("use crate::chunk::Chunk;", "chunk::Chunk"),
    ] {
        assert_reports(
            ("contexts/memory/domain/rule.rs", line),
            &format!("src/contexts/memory/domain/rule.rs: domain-io: {detail}"),
        );
    }
    assert_reports(
        (
            "shared/domain/hit.rs",
            "use crate::contexts::memory::Memory;",
        ),
        "src/shared/domain/hit.rs: domain-io: contexts::memory::Memory",
    );
}

#[test]
fn infrastructure_up_is_reported() {
    assert_reports(
        (
            "contexts/memory/infrastructure/memory_repository.rs",
            "use super::super::application::commands::save_memory::SaveMemory;",
        ),
        "src/contexts/memory/infrastructure/memory_repository.rs: infrastructure-up: \
         contexts::memory::application::commands::save_memory::SaveMemory",
    );
}

#[test]
fn query_writes_is_reported() {
    for writer in [
        "Indexer",
        "IndexLock",
        "IndexWriter",
        "MemoryRepository",
        "MemoryWriter",
    ] {
        assert_reports(
            (
                "contexts/memory/application/queries/count_memories.rs",
                &format!("fn count(from: &{writer}) {{}}"),
            ),
            &format!(
                "src/contexts/memory/application/queries/count_memories.rs: query-writes: {writer}"
            ),
        );
    }
}

#[test]
fn a_query_that_reaches_a_command_or_the_repository_module_is_reported() {
    for (line, detail) in [
        (
            "use super::super::commands::save_memory::SaveMemory;",
            "contexts::memory::application::commands::save_memory::SaveMemory",
        ),
        (
            "use crate::contexts::memory::infrastructure::memory_repository::*;",
            "memory_repository",
        ),
    ] {
        let file = "contexts/memory/application/queries/count_memories.rs";
        assert_reports((file, line), &format!("src/{file}: query-writes: {detail}"));
    }
}

#[test]
fn past_the_door_is_reported() {
    for layer in ["domain", "application", "infrastructure"] {
        assert_reports(
            (
                "interfaces/cli/memory.rs",
                &format!("use crate::contexts::memory::{layer}::Inner;"),
            ),
            &format!(
                "src/interfaces/cli/memory.rs: past-the-door: contexts::memory::{layer}::Inner"
            ),
        );
    }
}

#[test]
fn unknown_folder_is_reported() {
    for file in [
        "contexts/billing/mod.rs",
        "contexts/memory/helpers/ids.rs",
        "contexts/memory/helpers.rs",
        "contexts/memory/application/save_memory.rs",
        "contexts/memory/application/services/save_memory.rs",
        "shared/utils/mod.rs",
        "interfaces/grpc/mod.rs",
    ] {
        assert_reports(
            (file, ""),
            &format!("src/{file}: unknown-folder: not in \"Where new code goes\" in CLAUDE.md"),
        );
    }
}

fn assert_reports(broken: (&str, &str), expected: &str) {
    assert_eq!(
        broken_layers(&well_shaped_with(&[broken]).tree()),
        [expected]
    );
}

fn well_shaped_with(extra: &[(&str, &str)]) -> Fixture {
    let mut files = vec![
        (
            "lib.rs",
            "pub mod contexts; pub mod interfaces; pub mod shared;",
        ),
        ("chunk.rs", ""),
        ("config/mod.rs", ""),
        ("contexts/mod.rs", "pub mod memory;"),
        (
            "contexts/memory/mod.rs",
            "mod domain; mod application; mod infrastructure; pub use domain::memory::Memory;",
        ),
        (
            "contexts/memory/domain/memory.rs",
            "use super::confidence::Floor;
             use crate::config::Config;
             use crate::shared::domain::text::one_line;
             use std::path::Path;",
        ),
        ("contexts/memory/domain/confidence.rs", ""),
        (
            "contexts/memory/application/mod.rs",
            "pub mod commands; pub mod queries;",
        ),
        (
            "contexts/memory/application/commands/save_memory.rs",
            "use crate::contexts::memory::infrastructure::memory_repository::MemoryRepository;",
        ),
        (
            "contexts/memory/application/queries/list_memories.rs",
            "use crate::contexts::memory::infrastructure::memory_reader::MemoryReader;",
        ),
        (
            "contexts/memory/infrastructure/memory_repository.rs",
            "use crate::contexts::memory::domain::memory::Memory; use lbug::Connection;",
        ),
        (
            "contexts/memory/infrastructure/store/rows.rs",
            "use std::fs;",
        ),
        ("shared/mod.rs", "pub mod domain; pub mod infrastructure;"),
        ("shared/domain/text.rs", ""),
        ("shared/infrastructure/clock.rs", "use std::process::id;"),
        (
            "interfaces/cli/memory.rs",
            "use crate::contexts::memory::Memory;",
        ),
    ];
    files.retain(|(file, _)| extra.iter().all(|(replacing, _)| replacing != file));
    files.extend_from_slice(extra);
    Fixture::new(&files)
}

#[test]
fn only_index_paths_names_a_file_beside_the_index() {
    let by_hand: Vec<String> = ["src", "app/src"]
        .iter()
        .flat_map(|folder| file_names_built_outside_index_paths(&Tree::of(folder)))
        .collect();
    assert_eq!(
        by_hand, NAMED_ELSEWHERE,
        "give the name a method on IndexPaths in src/shared/infrastructure/index_paths.rs; \
         NAMED_ELSEWHERE lists the names that are staged copies or not beside the index"
    );
}

#[test]
fn a_file_name_built_by_hand_is_found_even_when_no_one_owns_it_yet() {
    let fixture = Fixture::new(&[
        ("lib.rs", ""),
        (
            "shared/infrastructure/index_paths.rs",
            r#"fn a(p: &Path) { p.with_extension("log"); }"#,
        ),
        (
            "shared/infrastructure/files.rs",
            r#"fn b(p: &Path) { p.with_extension("old"); }"#,
        ),
        (
            "hook.rs",
            r#"fn c(db: &Path) {
                db.with_extension("log");
                db.with_extension(format!("usage.{}", std::process::id()));
                db.with_extension(format!("mod.{session}"));
                db.with_extension("brand-new");
            }
            #[cfg(test)]
            mod tests { fn t(db: &Path) { db.with_extension("log"); } }"#,
        ),
    ]);
    assert_eq!(
        file_names_built_outside_index_paths(&fixture.tree()),
        [
            "hook.rs: brand-new",
            "hook.rs: log",
            "hook.rs: mod.{}",
            "hook.rs: usage.{}"
        ]
    );
}

#[test]
fn the_index_reader_holds_no_statement_that_writes() {
    for file in ["index_reader.rs", "query.rs"] {
        let path = Tree::of("src/shared/infrastructure/store").root.join(file);
        let text = std::fs::read_to_string(path).unwrap();
        let written = written_cypher(text.parse().unwrap());
        assert!(
            written.is_empty(),
            "{file} is the reading half of the store; put this in index_writer.rs: {written:#?}"
        );
    }
}

#[test]
fn a_statement_that_writes_is_told_from_one_that_reads() {
    let source = r#"
        /// CREATE in a comment
        fn a() { exec("MATCH (d) RETURN d.offset"); exec("MATCH (d) SET d.x = 1"); }
        fn b() { exec("MERGE (d)"); ["CREATE NODE TABLE"]; }
    "#;
    assert_eq!(
        written_cypher(source.parse().unwrap()),
        ["\"MATCH (d) SET d.x = 1\"", "\"MERGE (d)\""]
    );
}
