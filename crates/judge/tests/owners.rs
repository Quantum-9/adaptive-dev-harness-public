use judge::Result;
use judge::owners::Owners;
use proptest::prelude::*;
use proptest::test_runner::RngSeed;

fn owners(text: &str) -> Result<Owners> {
    Owners::parse(text)
}

fn lines(rows: &[&str]) -> String {
    format!("{}\n", rows.join("\n"))
}

fn protected(pattern: &str, paths: &[&str]) -> Result<Vec<bool>> {
    let parsed = owners(&format!("{pattern} @owner\n"))?;
    Ok(paths.iter().map(|path| parsed.protects(path)).collect())
}

fn check(pattern: &str, paths: &[&str], want: bool) -> Result<()> {
    let got = protected(pattern, paths)?;
    assert_eq!(got, vec![want; paths.len()], "{pattern} on {paths:?}");
    Ok(())
}

fn error_text(text: &str) -> String {
    match Owners::parse(text) {
        Ok(_) => String::new(),
        Err(error) => error.to_string(),
    }
}

#[test]
fn the_repository_protects_proofs_files_at_any_depth() -> Result<()> {
    let parsed = owners(include_str!("../../../.github/CODEOWNERS"))?;
    let file_name = concat!("proofs", ".rs");
    let unprotected: Vec<_> = ["", "crates/harness/src/", "examples/nested/deeper/"]
        .into_iter()
        .map(|directory| format!("{directory}{file_name}"))
        .filter(|path| !parsed.protects(path))
        .collect();
    assert!(unprotected.is_empty(), "unprotected paths: {unprotected:?}");
    Ok(())
}

#[test]
fn the_repository_protects_the_root_target_directory() -> Result<()> {
    let parsed = owners(include_str!("../../../.github/CODEOWNERS"))?;
    for path in [
        "target",
        "target/debug/judge",
        "target/history/debug/judge",
        "target/proof-tools/cache/.sha256",
    ] {
        assert!(parsed.protects(path), "unprotected path: {path}");
    }
    Ok(())
}

#[test]
fn the_repository_leaves_nested_target_directories_unprotected() -> Result<()> {
    let parsed = owners(include_str!("../../../.github/CODEOWNERS"))?;
    assert!(!parsed.protects("docs/target/a"));
    Ok(())
}

#[test]
fn rooted_directory_with_a_trailing_slash_protects_itself_and_everything_below() -> Result<()> {
    check(
        "/tests/shell/",
        &[
            "tests/shell",
            "tests/shell/a.sh",
            "tests/shell/x/y.sh",
            "tests/shell/x/y/z",
        ],
        true,
    )
}

#[test]
fn rooted_directory_with_a_trailing_slash_leaves_near_misses_alone() -> Result<()> {
    check(
        "/tests/shell/",
        &[
            "tests/a.sh",
            "tests/shell2/a.sh",
            "tests/shellx",
            "x/tests/shell/a.sh",
            "tests",
            "shell/a.sh",
        ],
        false,
    )
}

#[test]
fn rooted_path_without_a_slash_protects_a_file() -> Result<()> {
    check("/docs/rust.md", &["docs/rust.md"], true)?;
    check(
        "/docs/rust.md",
        &[
            "docs/rust.mdx",
            "docs/other.md",
            "docs",
            "x/docs/rust.md",
            "docs/rust",
        ],
        false,
    )
}

#[test]
fn rooted_path_without_a_slash_protects_a_directory_and_what_is_below_it() -> Result<()> {
    check("/docs", &["docs", "docs/a.md", "docs/x/y/z.md"], true)
}

#[test]
fn rooted_path_without_a_slash_leaves_near_misses_alone() -> Result<()> {
    check(
        "/docs",
        &[
            "docs2/a.md",
            "doc/a.md",
            "docs.md",
            "x/docs/a.md",
            "mydocs/a.md",
            "docs-old/a.md",
        ],
        false,
    )
}

#[test]
fn a_rooted_directory_with_and_without_a_trailing_slash_protects_the_same_paths() -> Result<()> {
    let paths = [
        "docs",
        "docs/a.md",
        "docs/x/y.md",
        "docs2/a.md",
        "x/docs/a.md",
        "doc/a.md",
        "a.md",
    ];
    assert_eq!(protected("/docs", &paths)?, protected("/docs/", &paths)?);
    assert_eq!(
        protected("/docs", &paths)?,
        vec![true, true, true, false, false, false, false]
    );
    Ok(())
}

#[test]
fn a_rooted_file_pattern_with_a_trailing_slash_protects_what_the_form_without_it_does() -> Result<()>
{
    let paths = [
        "docs/rust.md",
        "docs/rust.md/x",
        "docs/rust.mdx",
        "docs/a.md",
        "x/docs/rust.md",
    ];
    assert_eq!(
        protected("/docs/rust.md/", &paths)?,
        protected("/docs/rust.md", &paths)?
    );
    assert_eq!(
        protected("/docs/rust.md/", &paths)?,
        vec![true, true, false, false, false]
    );
    Ok(())
}

#[test]
fn a_nested_rooted_path_protects_nested_paths_only() -> Result<()> {
    check(
        "/docs/adr",
        &["docs/adr", "docs/adr/0001-x.md", "docs/adr/a/b.md"],
        true,
    )?;
    check(
        "/docs/adr",
        &[
            "docs/adr2/a.md",
            "docs/a.md",
            "docs",
            "x/docs/adr/a.md",
            "adr/a.md",
            "docs/ad/a.md",
        ],
        false,
    )
}

#[test]
fn a_nested_rooted_directory_with_a_trailing_slash_protects_nested_paths_only() -> Result<()> {
    check(
        "/docs/adr/",
        &["docs/adr", "docs/adr/0001-x.md", "docs/adr/a/b.md"],
        true,
    )?;
    check(
        "/docs/adr/",
        &["docs/adr2/a.md", "docs/a.md", "x/docs/adr/a.md"],
        false,
    )
}

#[test]
fn double_star_name_matches_a_file_at_any_depth() -> Result<()> {
    check(
        "**/Cargo.toml",
        &[
            "Cargo.toml",
            "a/Cargo.toml",
            "a/b/Cargo.toml",
            "crates/x/y/Cargo.toml",
        ],
        true,
    )
}

#[test]
fn double_star_name_matches_a_directory_of_that_name_and_what_is_below_it() -> Result<()> {
    check("**/Cargo.toml", &["Cargo.toml/x", "a/Cargo.toml/x/y"], true)
}

#[test]
fn double_star_name_leaves_longer_and_shorter_names_alone() -> Result<()> {
    check(
        "**/Cargo.toml",
        &[
            "Cargo.toml2",
            "xCargo.toml",
            "a/Cargo.toml.bak",
            "Cargo.tomlx/a",
            "a/Cargo",
            "a/toml",
            "Cargo.lock",
        ],
        false,
    )
}

#[test]
fn double_star_directory_matches_what_is_below_it_at_any_depth() -> Result<()> {
    check(
        "**/.cargo/",
        &[
            ".cargo/config.toml",
            "a/.cargo/config.toml",
            "a/b/.cargo/c/d",
            "crates/x/.cargo/y",
        ],
        true,
    )
}

#[test]
fn double_star_directory_leaves_near_misses_alone() -> Result<()> {
    check(
        "**/.cargo/",
        &[
            ".cargo2/x",
            "a/cargo/x",
            "a/.cargo2/x",
            "a/x.cargo/y",
            "config.toml",
        ],
        false,
    )
}

#[test]
fn double_star_name_with_and_without_a_trailing_slash_protects_what_is_below_it_alike() -> Result<()>
{
    let paths = [
        ".cargo/config",
        "a/.cargo/config",
        "a/b/.cargo/c/d",
        ".cargo2/x",
        "a/cargo/x",
        "x/y",
    ];
    assert_eq!(
        protected("**/.cargo", &paths)?,
        protected("**/.cargo/", &paths)?
    );
    assert_eq!(
        protected("**/.cargo", &paths)?,
        vec![true, true, true, false, false, false]
    );
    Ok(())
}

#[test]
fn matching_ignores_case_in_a_rooted_pattern() -> Result<()> {
    check(
        "/Docs/",
        &["docs/a.md", "DOCS/a.md", "dOcS/A.MD", "docs"],
        true,
    )?;
    check("/docs/Adr/", &["DOCS/adr/a.md", "docs/ADR/A.MD"], true)
}

#[test]
fn matching_ignores_case_in_a_double_star_name() -> Result<()> {
    check(
        "**/cargo.toml",
        &["Cargo.toml", "crates/X/CARGO.TOML", "a/Cargo.TOML"],
        true,
    )
}

#[test]
fn matching_ignores_case_in_a_double_star_directory() -> Result<()> {
    check("**/.CARGO/", &["a/.cargo/x", ".Cargo/config.toml"], true)
}

#[test]
fn matching_compares_whole_components() -> Result<()> {
    check(
        "/docs",
        &["docs2/a", "xdocs/a", "docs-old/a", "docs.md", "doc/a"],
        false,
    )?;
    check(
        "**/docs",
        &["a/docs2/b", "a/xdocs/b", "a/mydocs", "a/docs.md"],
        false,
    )
}

#[test]
fn a_rooted_pattern_does_not_match_the_same_name_deeper_down() -> Result<()> {
    check("/docs", &["a/docs/b.md", "a/b/docs", "x/docs"], false)?;
    check("/docs/", &["a/docs/b.md", "x/docs"], false)
}

#[test]
fn a_path_matches_when_any_line_matches() -> Result<()> {
    let parsed = owners(&lines(&[
        "/scripts/ @owner",
        "**/Cargo.toml @owner",
        "/.github/ @a @b",
    ]))?;
    assert!(parsed.protects("scripts/gate.sh"));
    assert!(parsed.protects("crates/x/Cargo.toml"));
    assert!(parsed.protects(".github/CODEOWNERS"));
    assert!(!parsed.protects("src/lib.rs"));
    assert!(!parsed.protects("scripts2/a.sh"));
    Ok(())
}

#[test]
fn blank_lines_are_skipped() -> Result<()> {
    let parsed = owners("\n/docs/ @owner\n\n   \n/scripts/ @owner\n\n")?;
    assert!(parsed.protects("docs/a.md"));
    assert!(parsed.protects("scripts/a.sh"));
    assert!(!parsed.protects("src/a.rs"));
    Ok(())
}

#[test]
fn text_without_lines_protects_nothing() -> Result<()> {
    for text in ["", "\n", "\n\n   \n"] {
        let parsed = owners(text)?;
        assert!(!parsed.protects("docs/a.md"), "{text:?}");
        assert!(!parsed.protects("Cargo.toml"), "{text:?}");
    }
    Ok(())
}

#[test]
fn several_owners_after_a_pattern_are_accepted() -> Result<()> {
    let parsed = owners("/docs/ @a @b/team\n")?;
    assert!(parsed.protects("docs/a.md"));
    Ok(())
}

#[test]
fn the_last_line_needs_no_newline() -> Result<()> {
    let parsed = owners("/docs/ @owner")?;
    assert!(parsed.protects("docs/a.md"));
    Ok(())
}

#[test]
fn a_pattern_without_an_owner_is_rejected_with_its_line_number() {
    let first = error_text("/docs\n");
    assert!(first.contains('1'), "{first}");
    let third = error_text("/aa @owner\n/bb @owner\n/cc\n");
    assert!(third.contains('3'), "{third}");
    assert!(!third.contains('1'), "{third}");
}

#[test]
fn a_missing_owner_error_names_the_line_of_the_pattern_not_an_earlier_one() {
    let second = error_text("/aa @owner\n/bb\n/cc @owner\n");
    assert!(second.contains('2'), "{second}");
    assert!(!second.contains('3'), "{second}");
}

#[test]
fn a_pattern_followed_only_by_spaces_has_no_owner() {
    assert!(Owners::parse("/docs   \n").is_err());
    assert!(Owners::parse("/aa @owner\n/docs\t\n").is_err());
}

fn accepted_or_unnumbered(owners: &[&str]) -> Vec<String> {
    owners
        .iter()
        .filter(|bad| {
            let third = error_text(&format!("/aa @owner\n/bb @owner\n/cc {bad}\n"));
            let fifth = error_text(&format!("\n\n\n\n/cc {bad}\n/dd @owner\n"));
            !third.contains('3') || !fifth.contains('5')
        })
        .map(|bad| (*bad).to_string())
        .collect()
}

#[test]
fn a_bare_name_as_an_owner_is_rejected_with_its_line_number() {
    let found = accepted_or_unnumbered(&["octocat", "@owner octocat", "octocat @owner"]);
    assert_eq!(found, Vec::<String>::new());
}

#[test]
fn an_email_address_as_an_owner_is_rejected_with_its_line_number() {
    let found = accepted_or_unnumbered(&[
        "dev@example.com",
        "@owner dev@example.com",
        "dev@example.com @owner",
    ]);
    assert_eq!(found, Vec::<String>::new());
}

#[test]
fn a_lone_at_sign_as_an_owner_is_rejected_with_its_line_number() {
    let found = accepted_or_unnumbered(&["@", "@owner @", "@ @owner"]);
    assert_eq!(found, Vec::<String>::new());
}

#[test]
fn an_owner_with_a_hash_in_its_name_is_rejected_with_its_line_number() {
    let found = accepted_or_unnumbered(&["@o;#note", "@owner @o;#note", "@o;#note @owner"]);
    assert_eq!(found, Vec::<String>::new());
}

#[test]
fn a_comment_line_is_rejected_with_its_line_number() {
    let third = error_text("/aa @owner\n/bb @owner\n# note\n");
    assert!(third.contains('3'), "{third}");
    let fifth = error_text("\n\n\n\n# note\n/dd @owner\n");
    assert!(fifth.contains('5'), "{fifth}");
}

#[test]
fn a_wildcard_pattern_is_rejected_with_its_line_number() {
    for pattern in [
        "*.rs",
        "/docs/*.md",
        "/a?",
        "/[ab]",
        "/a/**/b",
        "**/a/*",
        "!/docs",
    ] {
        let message = error_text(&format!("/aa @owner\n{pattern} @owner\n"));
        assert!(message.contains('2'), "{pattern}: {message}");
        assert!(
            Owners::parse(&format!("{pattern} @owner\n")).is_err(),
            "{pattern}"
        );
    }
}

#[test]
fn an_unsupported_pattern_error_names_its_own_line() {
    let message = error_text("/aa @owner\n/bb @owner\n/cc @owner\n*.rs @owner\n");
    assert!(message.contains('4'), "{message}");
    assert!(!message.contains('2'), "{message}");
}

#[test]
fn a_pattern_that_is_not_one_of_the_four_forms_is_rejected() {
    for pattern in ["docs", "docs/", "Cargo.toml"] {
        assert!(
            Owners::parse(&format!("{pattern} @owner\n")).is_err(),
            "{pattern}"
        );
    }
}

const COMPONENTS: &[&str] = &[
    "docs",
    "Docs",
    "docs2",
    "a",
    "Cargo.toml",
    "cargo.TOML",
    ".cargo",
];

#[derive(Clone, Debug)]
enum Pattern {
    Rooted(Vec<&'static str>, bool),
    Anywhere(&'static str, bool),
}

fn render(pattern: &Pattern) -> String {
    match pattern {
        Pattern::Rooted(parts, slash) => {
            format!("/{}{}", parts.join("/"), if *slash { "/" } else { "" })
        }
        Pattern::Anywhere(name, slash) => format!("**/{name}{}", if *slash { "/" } else { "" }),
    }
}

fn same(left: &str, right: &str) -> bool {
    left.eq_ignore_ascii_case(right)
}

fn reference(pattern: &Pattern, path: &[&str]) -> Option<bool> {
    match pattern {
        Pattern::Rooted(parts, _) => Some(
            path.len() >= parts.len()
                && parts
                    .iter()
                    .zip(path)
                    .all(|(left, right)| same(left, right)),
        ),
        Pattern::Anywhere(name, slash) => {
            let hits: Vec<usize> = path
                .iter()
                .enumerate()
                .filter(|(_, part)| same(name, part))
                .map(|(index, _)| index)
                .collect();
            let only_last = hits.len() == 1 && hits.first() == Some(&(path.len() - 1));
            if *slash && only_last {
                None
            } else {
                Some(!hits.is_empty())
            }
        }
    }
}

fn component() -> impl Strategy<Value = &'static str> {
    prop::sample::select(COMPONENTS.to_vec())
}

fn pattern() -> BoxedStrategy<Pattern> {
    prop_oneof![
        3 => (prop::collection::vec(component(), 1..3), any::<bool>())
            .prop_map(|(parts, slash)| Pattern::Rooted(parts, slash)),
        2 => (component(), any::<bool>()).prop_map(|(name, slash)| Pattern::Anywhere(name, slash)),
    ]
    .boxed()
}

fn config() -> ProptestConfig {
    ProptestConfig {
        cases: 2000,
        rng_seed: RngSeed::Fixed(21),
        failure_persistence: None,
        max_global_rejects: 4096,
        ..ProptestConfig::default()
    }
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn random_patterns_and_paths_match_a_component_list_reference(
        pattern in pattern(),
        path in prop::collection::vec(component(), 1..5),
    ) {
        let expected = reference(&pattern, &path);
        prop_assume!(expected.is_some());
        let parsed = Owners::parse(&format!("{} @owner\n", render(&pattern))).map_err(|error| TestCaseError::fail(error.to_string()))?;
        prop_assert_eq!(Some(parsed.protects(&path.join("/"))), expected, "{} on {:?}", render(&pattern), path);
    }
}
