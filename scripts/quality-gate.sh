#!/usr/bin/env bash
set -euo pipefail

# Zero-token deterministic 4-layer quality gate for OpenPaintR edits
# (especially outputs produced by local Qwen or quick iterations):
#   Layer 1: Diff Guard (protected files, task scope, Rust hygiene scan)
#   Layer 2: Structural Validators (10-locale i18n parity, Wasm effect SDK, desktop/MIME)
#   Layer 3: Rust fmt, strict clippy on affected crates, architecture/doc_links/third_party
#   Layer 4: Targeted crate & effect tests

usage() {
  cat <<'EOF'
Usage: scripts/quality-gate.sh [options]

Options:
  --task <name>       Task scope: general (default), i18n, scaffold-effect, unit-tests, docs, pr-triage
  --base <git-ref>    Compare commits from <git-ref>...HEAD in addition to working tree changes (default: HEAD)
  --allow-protected   Allow modifications to protected architecture/golden/policy files
  --skip-tests        Skip Layer 4 crate unit/integration tests (still runs Layers 1-3)
  -h, --help          Show this help text
EOF
}

TASK="general"
BASE="HEAD"
ALLOW_PROTECTED=0
SKIP_TESTS=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --task)
      TASK="${2:?--task requires a value}"
      shift 2
      ;;
    --base)
      BASE="${2:?--base requires a value}"
      shift 2
      ;;
    --allow-protected)
      ALLOW_PROTECTED=1
      shift
      ;;
    --skip-tests)
      SKIP_TESTS=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

case "$TASK" in
  general|i18n|scaffold-effect|unit-tests|docs|pr-triage) ;;
  *)
    echo "error: unknown --task '$TASK'" >&2
    exit 2
    ;;
esac

ROOT="$(git rev-parse --show-toplevel)"
cd "$ROOT"

echo "==> [Layer 1] Diff Guard (task=$TASK, base=$BASE)"
ANALYSIS_JSON="$(
  python3 - "$TASK" "$BASE" "$ALLOW_PROTECTED" <<'PY'
import fnmatch, json, os, re, subprocess, sys

task, base, allow_protected = sys.argv[1], sys.argv[2], sys.argv[3] == "1"

def git_lines(args):
    res = subprocess.run(["git", *args], capture_output=True, text=True, check=True)
    return [line for line in res.stdout.splitlines() if line.strip()]

changed = set()
if base != "HEAD":
    changed.update(git_lines(["diff", "--name-only", f"{base}...HEAD"]))
changed.update(git_lines(["diff", "--name-only", "HEAD"]))
changed.update(git_lines(["ls-files", "--others", "--exclude-standard"]))
changed_sorted = sorted(changed)

PROTECTED_PATTERNS = [
    "crates/openpaintr/tests/architecture.rs",
    "crates/openpaintr/tests/golden_cli.rs",
    "crates/openpaintr-core/tests/golden_pixels.rs",
    "crates/openpaintr-engine/tests/golden_*.rs",
    "crates/openpaintr-gui/src/tests/golden_*.rs",
    "deny.toml",
    "docs/architecture.md",
    "AGENTS.md",
]

errors = []
if not allow_protected:
    for path in changed_sorted:
        if any(fnmatch.fnmatch(path, pat) for pat in PROTECTED_PATTERNS):
            errors.append(f"protected file modified without --allow-protected: {path}")

def scope_ok(path):
    if task in ("general", "unit-tests"):
        return True
    if task == "pr-triage":
        return False
    if task == "i18n":
        return fnmatch.fnmatch(path, "translations/*.json") or fnmatch.fnmatch(
            path, "sdk/effects/*/i18n/*.json"
        )
    if task == "scaffold-effect":
        return (
            path.startswith("sdk/effects/")
            or path == "crates/openpaintr-plugins/tests/effects/mod.rs"
            or fnmatch.fnmatch(
                path, "crates/openpaintr-plugins/tests/effects/effect_*.rs"
            )
        )
    if task == "docs":
        return path.startswith("docs/") or path.endswith(".md")
    return True

out_of_scope = [p for p in changed_sorted if not scope_ok(p)]
if out_of_scope:
    errors.append(f"files outside '{task}' task scope: {out_of_scope}")

# Diff hygiene scan on added lines of changed .rs files
rs_diff_targets = [p for p in changed_sorted if p.endswith(".rs")]
if rs_diff_targets:
    diff_chunks = []
    if base != "HEAD":
        diff_chunks.append(
            subprocess.run(
                ["git", "diff", "-U0", f"{base}...HEAD", "--", *rs_diff_targets],
                capture_output=True, text=True, check=True,
            ).stdout
        )
    diff_chunks.append(
        subprocess.run(
            ["git", "diff", "-U0", "HEAD", "--", *rs_diff_targets],
            capture_output=True, text=True, check=True,
        ).stdout
    )
    # Untracked .rs files
    untracked_rs = set(git_lines(["ls-files", "--others", "--exclude-standard", "--", "*.rs"]))

    forbidden_always = [
        (re.compile(r"\bunsafe\b"), "unsafe keyword"),
        (re.compile(r"#\[\s*ignore\b"), "#[ignore]"),
        (re.compile(r"#\[\s*allow\("), "#[allow(...)]"),
        (re.compile(r"\btodo!\s*\("), "todo!()"),
        (re.compile(r"\bunimplemented!\s*\("), "unimplemented!()"),
        (re.compile(r"\bdbg!\s*\("), "dbg!()"),
    ]
    unwrap_re = re.compile(r"\.(unwrap|expect)\s*\(")

    def scan_file_for_test_regions(path):
        # Returns the set of 1-based line numbers inside #[cfg(test)] blocks.
        if not os.path.exists(path):
            return set()
        if "/tests/" in path or path.startswith("tests/"):
            return set(range(1, 200000))
        with open(path, "r", encoding="utf-8", errors="replace") as f:
            lines = f.readlines()
        test_lines = set()
        pending_cfg_test = False
        brace_depth = 0
        in_cfg_test = False
        for idx, line in enumerate(lines, 1):
            stripped = line.strip()
            if stripped.startswith("#[cfg(test)]"):
                pending_cfg_test = True
            opens = line.count("{")
            closes = line.count("}")
            if pending_cfg_test and not in_cfg_test:
                test_lines.add(idx)
                if opens > 0:
                    in_cfg_test = True
                    brace_depth = opens - closes
                    pending_cfg_test = False
                    if brace_depth <= 0:
                        in_cfg_test = False
                    continue
            elif in_cfg_test:
                test_lines.add(idx)
                brace_depth += opens - closes
                if brace_depth <= 0:
                    in_cfg_test = False
        return test_lines

    test_line_cache = {}
    for text in diff_chunks:
        cur_file = None
        new_line = 0
        for raw in text.splitlines():
            if raw.startswith("+++ b/"):
                cur_file = raw[6:]
                test_line_cache.setdefault(cur_file, scan_file_for_test_regions(cur_file))
            elif raw.startswith("@@ "):
                m = re.search(r"\+(\d+)", raw)
                if m:
                    new_line = int(m.group(1)) - 1
            elif raw.startswith("+") and not raw.startswith("+++"):
                new_line += 1
                if not cur_file:
                    continue
                code = raw[1:]
                stripped = code.lstrip()
                if stripped.startswith("//"):
                    continue
                for pat, label in forbidden_always:
                    if pat.search(code):
                        errors.append(f"disallowed {label} added at {cur_file}:{new_line}")
                if unwrap_re.search(code) and new_line not in test_line_cache.get(cur_file, set()):
                    # Allow unwrap/expect inside `mod tests` or test crates
                    errors.append(
                        f"added .unwrap()/.expect() outside test code at {cur_file}:{new_line}"
                    )

    for path in sorted(untracked_rs):
        tlines = scan_file_for_test_regions(path)
        with open(path, "r", encoding="utf-8", errors="replace") as f:
            for idx, code in enumerate(f, 1):
                if code.lstrip().startswith("//"):
                    continue
                for pat, label in forbidden_always:
                    if pat.search(code):
                        errors.append(f"disallowed {label} in new file {path}:{idx}")
                if unwrap_re.search(code) and idx not in tlines:
                    errors.append(f"added .unwrap()/.expect() outside test code at {path}:{idx}")

affected_crates = set()
integration_crates = set()
touched_effects = set()
has_rust_ws = False
has_docs = False
has_translations = False
has_packaging = False

for path in changed_sorted:
    if path.startswith("crates/"):
        parts = path.split("/")
        if len(parts) >= 2:
            crate = parts[1]
            affected_crates.add(crate)
            if len(parts) >= 3 and parts[2] == "tests":
                integration_crates.add(crate)
        if path.endswith(".rs") or path.endswith("Cargo.toml"):
            has_rust_ws = True
    elif path == "Cargo.toml" or path == "Cargo.lock":
        has_rust_ws = True
    elif path.startswith("sdk/effects/"):
        parts = path.split("/")
        if len(parts) >= 3 and os.path.isdir(os.path.join("sdk/effects", parts[2])):
            touched_effects.add(parts[2])
    if fnmatch.fnmatch(path, "translations/*.json"):
        has_translations = True
    if path.endswith(".md"):
        has_docs = True
    if path in ("packaging/openpaintr.desktop", "packaging/openpaintr.xml"):
        has_packaging = True

if errors:
    for err in errors:
        sys.stderr.write(f"FAIL [Layer 1]: {err}\n")
    sys.exit(1)

print(json.dumps({
    "changed": changed_sorted,
    "affected_crates": sorted(affected_crates),
    "integration_crates": sorted(integration_crates),
    "touched_effects": sorted(touched_effects),
    "has_rust_ws": has_rust_ws,
    "has_docs": has_docs,
    "has_translations": has_translations,
    "has_packaging": has_packaging,
}))
PY
)" || exit 1

echo "  Changed files analyzed cleanly."

check_i18n_dir() {
  local dir="$1"
  python3 - "$dir" <<'PY'
import json, os, re, sys

root = sys.argv[1]
EXPECTED = [
    "ar-sa.json", "de-de.json", "en-us.json", "es-es.json", "fr-fr.json",
    "it-it.json", "ja-jp.json", "pt-br.json", "ru-ru.json", "zh-cn.json",
]

def no_dup_pairs(pairs):
    seen = {}
    for k, v in pairs:
        if k in seen:
            raise ValueError(f"duplicate key '{k}'")
        seen[k] = v
    return seen

catalogs = {}
for fname in EXPECTED:
    fpath = os.path.join(root, fname)
    if not os.path.isfile(fpath):
        sys.stderr.write(f"FAIL [Layer 2]: missing translation catalog {fpath}\n")
        sys.exit(1)
    try:
        with open(fpath, "r", encoding="utf-8") as f:
            data = json.load(f, object_pairs_hook=no_dup_pairs)
    except Exception as exc:
        sys.stderr.write(f"FAIL [Layer 2]: invalid JSON in {fpath}: {exc}\n")
        sys.exit(1)
    if not isinstance(data, dict):
        sys.stderr.write(f"FAIL [Layer 2]: {fpath} root must be a JSON object\n")
        sys.exit(1)
    for k, v in data.items():
        if not isinstance(v, str) or not v.strip():
            sys.stderr.write(f"FAIL [Layer 2]: empty or non-string translation '{k}' in {fpath}\n")
            sys.exit(1)
    catalogs[fname] = data

base = catalogs["en-us.json"]
base_keys = set(base)
ph_re = re.compile(r"\{[^{}]+\}")

for fname, data in catalogs.items():
    keys = set(data)
    missing = sorted(base_keys - keys)
    extra = sorted(keys - base_keys)
    if missing or extra:
        sys.stderr.write(f"FAIL [Layer 2]: {os.path.join(root, fname)} key mismatch: missing={missing} extra={extra}\n")
        sys.exit(1)
    for k in base_keys:
        if sorted(ph_re.findall(base[k])) != sorted(ph_re.findall(data[k])):
            sys.stderr.write(
                f"FAIL [Layer 2]: placeholder mismatch in {os.path.join(root, fname)} key '{k}': "
                f"en={ph_re.findall(base[k])} vs {fname}={ph_re.findall(data[k])}\n"
            )
            sys.exit(1)

print(f"  i18n OK: {root} ({len(base_keys)} keys x {len(EXPECTED)} catalogs)")
PY
}

readarray -t AFFECTED_CRATES < <(python3 -c 'import json,sys; print("\n".join(json.loads(sys.argv[1])["affected_crates"]))' "$ANALYSIS_JSON")
readarray -t INTEGRATION_CRATES < <(python3 -c 'import json,sys; print("\n".join(json.loads(sys.argv[1])["integration_crates"]))' "$ANALYSIS_JSON")
readarray -t TOUCHED_EFFECTS < <(python3 -c 'import json,sys; print("\n".join(json.loads(sys.argv[1])["touched_effects"]))' "$ANALYSIS_JSON")
HAS_RUST_WS="$(python3 -c 'import json,sys; print(int(json.loads(sys.argv[1])["has_rust_ws"]))' "$ANALYSIS_JSON")"
HAS_DOCS="$(python3 -c 'import json,sys; print(int(json.loads(sys.argv[1])["has_docs"]))' "$ANALYSIS_JSON")"
HAS_TRANSLATIONS="$(python3 -c 'import json,sys; print(int(json.loads(sys.argv[1])["has_translations"]))' "$ANALYSIS_JSON")"
HAS_PACKAGING="$(python3 -c 'import json,sys; print(int(json.loads(sys.argv[1])["has_packaging"]))' "$ANALYSIS_JSON")"

echo "==> [Layer 2] Structural Validators"
if [[ "$TASK" == "i18n" ]] || [[ "$HAS_TRANSLATIONS" == "1" ]]; then
  check_i18n_dir "$ROOT/translations"
fi

if [[ ${#TOUCHED_EFFECTS[@]} -gt 0 ]]; then
  for eff in "${TOUCHED_EFFECTS[@]}"; do
    [[ -n "$eff" ]] || continue
    eff_dir="$ROOT/sdk/effects/$eff"
    if [[ -d "$eff_dir/i18n" ]]; then
      check_i18n_dir "$eff_dir/i18n"
    fi
    if [[ -f "$eff_dir/Cargo.toml" ]]; then
      echo "  Validating effect crate: $eff"
      cargo fmt --manifest-path "$eff_dir/Cargo.toml" --check
      cargo clippy --locked --all-targets --manifest-path "$eff_dir/Cargo.toml" -- -D warnings
      cargo test --locked --manifest-path "$eff_dir/Cargo.toml"
      cargo build --locked --release --target wasm32-wasip2 --manifest-path "$eff_dir/Cargo.toml"
    fi
  done
fi

if [[ "$HAS_PACKAGING" == "1" ]]; then
  if command -v desktop-file-validate >/dev/null 2>&1; then
    desktop-file-validate packaging/openpaintr.desktop
  fi
  python3 -c "import xml.etree.ElementTree as ET; ET.parse('packaging/openpaintr.xml')"
  echo "  Packaging metadata OK."
fi

echo "==> [Layer 3] Format, Clippy, and Architecture"
if [[ "$HAS_RUST_WS" == "1" ]]; then
  cargo fmt --all --check
  if [[ ${#AFFECTED_CRATES[@]} -eq 0 ]] || printf '%s\n' "${AFFECTED_CRATES[@]}" | grep -qx "openpaintr"; then
    cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
  else
    pkg_flags=()
    for c in "${AFFECTED_CRATES[@]}"; do
      [[ -n "$c" ]] && pkg_flags+=(-p "$c")
    done
    cargo clippy --locked "${pkg_flags[@]}" --all-targets --all-features -- -D warnings
  fi
  cargo test --locked -p openpaintr --test architecture --test doc_links --test third_party
elif [[ "$HAS_DOCS" == "1" ]]; then
  cargo test --locked -p openpaintr --test doc_links
else
  echo "  No workspace Rust or Markdown changes; skipping Rust/doc checks."
fi

echo "==> [Layer 4] Targeted Crate Tests"
if [[ "$SKIP_TESTS" == "1" ]]; then
  echo "  Skipped (--skip-tests)."
else
  for c in "${AFFECTED_CRATES[@]}"; do
    [[ -n "$c" ]] || continue
    cargo test --locked -p "$c" --lib
  done
  for c in "${INTEGRATION_CRATES[@]}"; do
    [[ -n "$c" ]] || continue
    cargo test --locked -p "$c" --tests
  done
  if [[ ${#TOUCHED_EFFECTS[@]} -gt 0 ]]; then
    cargo test --locked -p openpaintr-plugins --test plugin_suite suite::builtin::
  fi
fi

echo "PASS: quality-gate completed (task=$TASK)"
