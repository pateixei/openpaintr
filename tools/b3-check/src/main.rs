use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

use proc_macro2::Span;
use syn::{
    Attribute, ImplItemFn, ItemFn, ItemImpl, ItemMod, ItemTrait, TraitItemFn,
    spanned::Spanned,
    visit::{self, Visit},
};

const DEFAULT_THRESHOLD: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
struct FnRecord {
    name: String,
    start_line: usize,
    end_line: usize,
    lines: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FindingKind {
    New,
    Crossed,
    ModifiedOver,
    Historical,
}

impl FindingKind {
    fn label(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Crossed => "crossed_limit",
            Self::ModifiedOver => "modified_over_limit",
            Self::Historical => "historical",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Finding {
    file: String,
    name: String,
    start_line: usize,
    lines: usize,
    kind: FindingKind,
}

#[derive(Debug)]
struct Config {
    root: PathBuf,
    threshold: usize,
    base: Option<String>,
    all: bool,
    include_historical: bool,
    strict_base: bool,
    files: Vec<PathBuf>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            root: PathBuf::from("."),
            threshold: DEFAULT_THRESHOLD,
            base: None,
            all: false,
            include_historical: false,
            strict_base: false,
            files: Vec::new(),
        }
    }
}

fn is_cfg_test(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        if !attr.path().is_ident("cfg") {
            return false;
        }
        let mut found = false;
        let _ = attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("test") {
                found = true;
            }
            Ok(())
        });
        found
    })
}

fn line_range(sig_span: Span, brace_end_span: Span) -> (usize, usize, usize) {
    let start = sig_span.start().line;
    let end = brace_end_span.end().line;
    let lines = end.saturating_sub(start) + 1;
    (start, end, lines)
}

fn type_label(ty: &syn::Type) -> String {
    let raw = quote_tokens(ty);
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn quote_tokens(ty: &syn::Type) -> String {
    match ty {
        syn::Type::Path(path) => path
            .path
            .segments
            .iter()
            .map(|seg| seg.ident.to_string())
            .collect::<Vec<_>>()
            .join("::"),
        syn::Type::Reference(r) => format!("&{}", type_label(&r.elem)),
        _ => "_".to_owned(),
    }
}

struct FnCollector {
    scope: Vec<String>,
    functions: Vec<FnRecord>,
}

impl FnCollector {
    fn new() -> Self {
        Self {
            scope: Vec::new(),
            functions: Vec::new(),
        }
    }

    fn qualified_name(&self, name: &str) -> String {
        if self.scope.is_empty() {
            name.to_owned()
        } else {
            format!("{}::{name}", self.scope.join("::"))
        }
    }
}

impl<'ast> Visit<'ast> for FnCollector {
    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        if is_cfg_test(&node.attrs) {
            return;
        }
        self.scope.push(node.ident.to_string());
        visit::visit_item_mod(self, node);
        self.scope.pop();
    }

    fn visit_item_impl(&mut self, node: &'ast ItemImpl) {
        if is_cfg_test(&node.attrs) {
            return;
        }
        let label = match &node.trait_ {
            Some((_, path, _)) => {
                let trait_name = path
                    .segments
                    .iter()
                    .map(|seg| seg.ident.to_string())
                    .collect::<Vec<_>>()
                    .join("::");
                format!("<{} as {trait_name}>", type_label(&node.self_ty))
            }
            None => type_label(&node.self_ty),
        };
        self.scope.push(label);
        visit::visit_item_impl(self, node);
        self.scope.pop();
    }

    fn visit_item_trait(&mut self, node: &'ast ItemTrait) {
        if is_cfg_test(&node.attrs) {
            return;
        }
        self.scope.push(node.ident.to_string());
        visit::visit_item_trait(self, node);
        self.scope.pop();
    }

    fn visit_item_fn(&mut self, node: &'ast ItemFn) {
        if is_cfg_test(&node.attrs) {
            return;
        }
        let (start_line, end_line, lines) =
            line_range(node.sig.span(), node.block.brace_token.span.close());
        let name = self.qualified_name(&node.sig.ident.to_string());
        self.functions.push(FnRecord {
            name,
            start_line,
            end_line,
            lines,
        });
        visit::visit_item_fn(self, node);
    }

    fn visit_impl_item_fn(&mut self, node: &'ast ImplItemFn) {
        if is_cfg_test(&node.attrs) {
            return;
        }
        let (start_line, end_line, lines) =
            line_range(node.sig.span(), node.block.brace_token.span.close());
        let name = self.qualified_name(&node.sig.ident.to_string());
        self.functions.push(FnRecord {
            name,
            start_line,
            end_line,
            lines,
        });
        visit::visit_impl_item_fn(self, node);
    }

    fn visit_trait_item_fn(&mut self, node: &'ast TraitItemFn) {
        if is_cfg_test(&node.attrs) {
            return;
        }
        if let Some(default) = &node.default {
            let (start_line, end_line, lines) =
                line_range(node.sig.span(), default.brace_token.span.close());
            let name = self.qualified_name(&node.sig.ident.to_string());
            self.functions.push(FnRecord {
                name,
                start_line,
                end_line,
                lines,
            });
            visit::visit_trait_item_fn(self, node);
        }
    }
}

fn collect_functions(source: &str, path: &Path) -> Result<Vec<FnRecord>, String> {
    let syntax =
        syn::parse_file(source).map_err(|err| format!("parse {}: {err}", path.display()))?;
    let mut collector = FnCollector::new();
    collector.visit_file(&syntax);
    Ok(collector.functions)
}

fn is_eligible_source(rel: &str) -> bool {
    let normalized = rel.replace('\\', "/");
    normalized.starts_with("crates/")
        && normalized.contains("/src/")
        && !normalized.contains("/src/tests/")
        && normalized.ends_with(".rs")
}

fn walk_rust_files(dir: &Path, root: &Path, out: &mut Vec<String>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|err| format!("read {}: {err}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|err| format!("entry in {}: {err}", dir.display()))?;
        let path = entry.path();
        if path.is_dir() {
            walk_rust_files(&path, root, out)?;
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            if is_eligible_source(&rel) {
                out.push(rel);
            }
        }
    }
    Ok(())
}

fn discover_all_sources(root: &Path) -> Result<Vec<String>, String> {
    let crates = root.join("crates");
    if !crates.is_dir() {
        return Err(format!("missing directory: {}", crates.display()));
    }
    let mut files = Vec::new();
    let entries = fs::read_dir(&crates).map_err(|err| format!("read crates/: {err}"))?;
    for entry in entries {
        let entry = entry.map_err(|err| format!("entry in crates/: {err}"))?;
        let src = entry.path().join("src");
        if src.is_dir() {
            walk_rust_files(&src, root, &mut files)?;
        }
    }
    files.sort();
    Ok(files)
}

fn git_output(root: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .map_err(|err| format!("run git {}: {err}", args.join(" ")))?;
    if !output.status.success() {
        return Err(format!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn resolve_base(root: &Path, base: &str) -> Result<String, String> {
    let sha = git_output(root, &["rev-parse", "--verify", "--quiet", base])?;
    let trimmed = sha.trim().to_owned();
    if trimmed.is_empty() {
        return Err(format!("empty revision for base {base}"));
    }
    Ok(trimmed)
}

fn changed_lines_by_file(
    root: &Path,
    base_sha: &str,
) -> Result<BTreeMap<String, BTreeSet<usize>>, String> {
    let diff = git_output(
        root,
        &[
            "diff",
            "--unified=0",
            "--no-color",
            base_sha,
            "--",
            "crates",
        ],
    )?;
    let mut map: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
    let mut current_file: Option<String> = None;

    for line in diff.lines() {
        if let Some(rest) = line.strip_prefix("+++ b/") {
            current_file = if is_eligible_source(rest) {
                Some(rest.to_owned())
            } else {
                None
            };
            continue;
        }
        if line.starts_with("+++ /dev/null") {
            current_file = None;
            continue;
        }
        if let (Some(file), Some(rest)) = (&current_file, line.strip_prefix("@@ "))
            && let Some((_, plus_part)) = rest.split_once(" +")
            && let Some((range_str, _)) = plus_part.split_once(' ')
        {
            let (start, count) = match range_str.split_once(',') {
                Some((s, c)) => (
                    s.parse::<usize>().unwrap_or(0),
                    c.parse::<usize>().unwrap_or(1),
                ),
                None => (range_str.parse::<usize>().unwrap_or(0), 1),
            };
            let entry = map.entry(file.clone()).or_default();
            if count == 0 {
                if start > 0 {
                    entry.insert(start);
                }
            } else {
                for l in start..start + count {
                    entry.insert(l);
                }
            }
        }
    }

    // Include untracked eligible Rust files as fully new.
    if let Ok(untracked) = git_output(
        root,
        &["ls-files", "--others", "--exclude-standard", "--", "crates"],
    ) {
        for raw in untracked.lines() {
            let norm = raw.replace('\\', "/");
            if is_eligible_source(&norm) {
                map.entry(norm).or_default();
            }
        }
    }
    Ok(map)
}

fn read_file_at_rev(root: &Path, rev: &str, rel: &str) -> Option<String> {
    let spec = format!("{rev}:{rel}");
    git_output(root, &["show", &spec]).ok()
}

fn scan_all(config: &Config) -> Result<Vec<Finding>, String> {
    let files = if config.files.is_empty() {
        discover_all_sources(&config.root)?
    } else {
        config
            .files
            .iter()
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .collect()
    };
    let mut findings = Vec::new();
    for rel in files {
        let path = config.root.join(&rel);
        if !path.is_file() {
            continue;
        }
        let source =
            fs::read_to_string(&path).map_err(|err| format!("read {}: {err}", path.display()))?;
        for f in collect_functions(&source, &path)? {
            if f.lines > config.threshold {
                findings.push(Finding {
                    file: rel.clone(),
                    name: f.name,
                    start_line: f.start_line,
                    lines: f.lines,
                    kind: FindingKind::Historical,
                });
            }
        }
    }
    Ok(findings)
}

fn scan_against_base(config: &Config, base_sha: &str) -> Result<Vec<Finding>, String> {
    let changed = changed_lines_by_file(&config.root, base_sha)?;
    let mut findings = Vec::new();

    for (rel, lines_touched) in changed {
        let path = config.root.join(&rel);
        if !path.is_file() {
            continue;
        }
        let source =
            fs::read_to_string(&path).map_err(|err| format!("read {}: {err}", path.display()))?;
        let current = collect_functions(&source, &path)?;
        let old_by_name: BTreeMap<String, usize> =
            match read_file_at_rev(&config.root, base_sha, &rel) {
                Some(old_source) => collect_functions(&old_source, Path::new(&rel))
                    .unwrap_or_default()
                    .into_iter()
                    .map(|r| (r.name, r.lines))
                    .collect(),
                None => BTreeMap::new(),
            };

        for f in current {
            if f.lines <= config.threshold {
                continue;
            }
            let kind = match old_by_name.get(&f.name) {
                None => FindingKind::New,
                Some(&old_len) if old_len <= config.threshold => FindingKind::Crossed,
                Some(_) => {
                    let touched = lines_touched
                        .range(f.start_line..=f.end_line)
                        .next()
                        .is_some();
                    if touched {
                        FindingKind::ModifiedOver
                    } else {
                        FindingKind::Historical
                    }
                }
            };
            if kind == FindingKind::Historical && !config.include_historical {
                continue;
            }
            findings.push(Finding {
                file: rel.clone(),
                name: f.name,
                start_line: f.start_line,
                lines: f.lines,
                kind,
            });
        }
    }
    Ok(findings)
}

fn emit_findings(findings: &[Finding], threshold: usize) {
    let in_actions = env::var("GITHUB_ACTIONS").is_ok_and(|v| v == "true");
    let summary_path = env::var_os("GITHUB_STEP_SUMMARY").filter(|p| !p.is_empty());

    if findings.is_empty() {
        println!("B3 check: no functions over {threshold} lines detected.");
        return;
    }

    for f in findings {
        println!(
            "WARNING [B3]: {}:{} {} ({} lines > {}) [{}] — architecture review and human approval required",
            f.file,
            f.start_line,
            f.name,
            f.lines,
            threshold,
            f.kind.label()
        );
        if in_actions {
            println!(
                "::warning file={},line={},title=B3 architecture review::{} has {} lines (> {}, {}) — B3: HUMAN APPROVAL REQUIRED",
                f.file,
                f.start_line,
                f.name,
                f.lines,
                threshold,
                f.kind.label()
            );
        }
    }

    if let Some(path) = summary_path
        && let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path)
    {
        let _ = writeln!(
            file,
            "### B3 Architecture Review Alerts (>{threshold} lines)\n"
        );
        let _ = writeln!(file, "| File | Line | Function | Lines | Kind | Status |");
        let _ = writeln!(file, "| --- | ---: | --- | ---: | --- | --- |");
        for f in findings {
            let _ = writeln!(
                file,
                "| `{}` | {} | `{}` | {} | `{}` | `B3: HUMAN APPROVAL REQUIRED` |",
                f.file,
                f.start_line,
                f.name,
                f.lines,
                f.kind.label()
            );
        }
        let _ = writeln!(file);
    }
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Config, String> {
    let mut cfg = Config::default();
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--root" => {
                cfg.root = PathBuf::from(it.next().ok_or("--root requires a path")?);
            }
            "--threshold" => {
                let raw = it.next().ok_or("--threshold requires a number")?;
                cfg.threshold = raw
                    .parse::<usize>()
                    .map_err(|_| format!("invalid --threshold: {raw}"))?;
            }
            "--base" => {
                cfg.base = Some(it.next().ok_or("--base requires a git ref")?);
            }
            "--all" => cfg.all = true,
            "--include-historical" => cfg.include_historical = true,
            "--strict-base" => cfg.strict_base = true,
            "--files" => {
                for f in it.by_ref() {
                    cfg.files.push(PathBuf::from(f));
                }
            }
            "--help" | "-h" => {
                println!(
                    "Usage: openpaintr-b3-check [--root DIR] [--threshold N] [--base REF | --all | --files ...] [--include-historical] [--strict-base]"
                );
                std::process::exit(0);
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok(cfg)
}

fn main() -> ExitCode {
    let config = match parse_args(env::args().skip(1)) {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::from(2);
        }
    };

    let result = if config.all || !config.files.is_empty() {
        scan_all(&config)
    } else if let Some(base) = &config.base {
        match resolve_base(&config.root, base) {
            Ok(sha) => scan_against_base(&config, &sha),
            Err(err) => {
                if config.strict_base {
                    eprintln!("error: cannot resolve --base {base}: {err}");
                    return ExitCode::from(2);
                }
                eprintln!(
                    "B3 notice: cannot resolve base '{base}' ({err}); falling back to full scan"
                );
                scan_all(&config)
            }
        }
    } else {
        scan_all(&config)
    };

    match result {
        Ok(findings) => {
            emit_findings(&findings, config.threshold);
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("B3 scanner error: {err}");
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn long_body(lines: usize) -> String {
        (0..lines)
            .map(|i| format!("    let x_{i} = {i};"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn handles_raw_strings_and_nested_block_comments() {
        let src = r##"
fn tricky() {
    let s = r#"
        {
            "close": "}"
        }
    "#;
    /* outer /* nested } { */ still comment } */
    let _ = s;
}
"##;
        let fns = collect_functions(src, Path::new("test.rs")).expect("parse ok");
        assert_eq!(fns.len(), 1);
        assert_eq!(fns[0].name, "tricky");
        assert_eq!(fns[0].lines, 9);
    }

    #[test]
    fn skips_cfg_test_modules_and_functions() {
        let src = format!(
            "fn shipped() {{\n{}\n}}\n#[cfg(test)]\nmod tests {{\n    fn huge_test() {{\n{}\n    }}\n}}\n#[cfg(test)]\nfn lone_test() {{\n{}\n}}\n",
            long_body(3),
            long_body(210),
            long_body(210),
        );
        let fns = collect_functions(&src, Path::new("test.rs")).expect("parse ok");
        assert_eq!(fns.len(), 1);
        assert_eq!(fns[0].name, "shipped");
    }

    #[test]
    fn measures_multiline_signatures_and_impl_methods() {
        let src = format!(
            "struct Foo;\nimpl Foo {{\n    pub async fn bar<T>(\n        x: T,\n    ) -> T\n    where\n        T: Copy,\n    {{\n{}\n        x\n    }}\n}}\n",
            long_body(195),
        );
        let fns = collect_functions(&src, Path::new("test.rs")).expect("parse ok");
        assert_eq!(fns.len(), 1);
        assert_eq!(fns[0].name, "Foo::bar");
        assert_eq!(fns[0].lines, 203);
    }

    #[test]
    fn exact_200_line_function_is_not_over_threshold() {
        let src = format!("fn exactly_200() {{\n{}\n}}\n", long_body(198));
        let fns = collect_functions(&src, Path::new("test.rs")).expect("parse ok");
        assert_eq!(fns.len(), 1);
        assert_eq!(fns[0].lines, 200);
        assert!(fns[0].lines <= 200);
    }

    #[test]
    fn detects_trait_default_methods() {
        let src = format!(
            "trait MyTrait {{\n    fn defaulted(&self) {{\n{}\n    }}\n}}\n",
            long_body(205),
        );
        let fns = collect_functions(&src, Path::new("test.rs")).expect("parse ok");
        assert_eq!(fns.len(), 1);
        assert_eq!(fns[0].name, "MyTrait::defaulted");
        assert_eq!(fns[0].lines, 207);
    }
}
