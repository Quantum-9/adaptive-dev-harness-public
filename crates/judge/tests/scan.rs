use judge::Result;
use judge::scan::{Hits, hits, lint_levels};
use proc_macro2::{Delimiter, TokenStream, TokenTree};
use proptest::prelude::*;
use proptest::test_runner::RngSeed;
use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;

type Case = std::result::Result<(), TestCaseError>;

fn config(seed: u64, cases: u32) -> ProptestConfig {
    ProptestConfig {
        cases,
        rng_seed: RngSeed::Fixed(seed),
        failure_persistence: None,
        max_global_rejects: 4096,
        ..ProptestConfig::default()
    }
}

fn text(lines: &[&str]) -> String {
    format!("{}\n", lines.join("\n"))
}

fn every_line(source: &str) -> BTreeSet<usize> {
    (1..=source.split('\n').count()).collect()
}

fn scan(path: &str, source: &str, added: &BTreeSet<usize>) -> Result<Hits> {
    let mut found = hits(path, source, added)?;
    found.sort_unstable();
    Ok(found)
}

fn scan_all(path: &str, source: &str) -> Result<Hits> {
    scan(path, source, &every_line(source))
}

fn scan_lines(path: &str, source: &str, lines: &[usize]) -> Result<Hits> {
    scan(path, source, &lines.iter().copied().collect())
}

fn suppressions(path: &str, source: &str) -> Result<Hits> {
    let mut found = scan_all(path, source)?;
    found.retain(|hit| hit.1 != "comment");
    Ok(found)
}

fn sorted_hits(want: &[(usize, &'static str)]) -> Hits {
    let mut sorted = want.to_vec();
    sorted.sort_unstable();
    sorted
}

fn check_any_added(source: &str, want: &[(usize, &'static str)]) -> Result<()> {
    let all = every_line(source);
    let one_each = all.iter().map(|line| BTreeSet::from([*line]));
    for added in one_each.chain([BTreeSet::new(), all.clone()]) {
        let got = scan("src/a.rs", source, &added)?;
        assert_eq!(got, sorted_hits(want), "{added:?} of {source:?}");
    }
    Ok(())
}

fn check(path: &str, source: &str, want: &[(usize, &'static str)]) -> Result<()> {
    let got = scan_all(path, source)?;
    assert_eq!(got, sorted_hits(want), "{path}: {source:?}");
    Ok(())
}

fn check_rust(source: &str, want: &[(usize, &'static str)]) -> Result<()> {
    check("src/a.rs", source, want)
}

fn check_suppressions(source: &str, want: &[(usize, &'static str)]) -> Result<()> {
    let got = suppressions("src/a.rs", source)?;
    assert_eq!(got, sorted_hits(want), "{source:?}");
    Ok(())
}

fn check_each(path: &str, sources: &[&str], want: &[(usize, &'static str)]) -> Result<()> {
    for source in sources {
        check(path, source, want)?;
    }
    Ok(())
}

fn check_each_rust(sources: &[&str], want: &[(usize, &'static str)]) -> Result<()> {
    check_each("src/a.rs", sources, want)
}

fn check_lint(manifest: &str, want: &[(&str, &str)]) -> Result<()> {
    let expected: BTreeMap<String, String> = want
        .iter()
        .map(|(key, level)| ((*key).to_string(), (*level).to_string()))
        .collect();
    assert_eq!(lint_levels(manifest)?, expected, "{manifest}");
    Ok(())
}

#[test]
fn invisible_mark_inside_a_suppression_hides_nothing() -> Result<()> {
    for mark in ['\u{200e}', '\u{200f}', '\u{0085}', '\u{2028}', '\u{2029}'] {
        let source = format!(
            "#[allow{mark}(dead_code)]\n#[expect{mark}(dead_code)]\n#[rustfmt::{mark}skip]\nfn f() {{}}\n"
        );
        check_rust(&source, &[(1, "allow"), (2, "expect"), (3, "rustfmt-skip")])?;
    }
    Ok(())
}

#[test]
fn invisible_mark_in_quoted_text_does_not_make_a_suppression() -> Result<()> {
    check_rust(
        "const S: &str = \"#[allow\u{200e}(dead_code)] #[expect\u{200f}(dead_code)]\";\n#[allow (dead_code)]\nfn f() {}\n",
        &[(2, "allow")],
    )
}

#[test]
fn comment_after_quoted_text_over_several_lines_is_reported() -> Result<()> {
    let source = text(&[
        "x=\"one",
        "two\" # shellcheck disable=SC2034",
        "y='one",
        "two' # ordinary comment",
    ]);
    check(
        "scripts/a.sh",
        &source,
        &[(2, "shellcheck-directive"), (4, "comment")],
    )
}

#[test]
fn single_line_shell_quotes_leave_only_the_real_comments() -> Result<()> {
    let source = text(&[
        "x=\"# shellcheck disable=SC2034\" # ordinary comment",
        "y='# ordinary text' # shellcheck disable=SC2034",
    ]);
    check(
        "scripts/a.sh",
        &source,
        &[(1, "comment"), (2, "shellcheck-directive")],
    )
}

#[test]
fn lifetime_or_interpreter_line_before_a_quote_hides_nothing() -> Result<()> {
    let sources = [
        text(&[r#"m!('r"\"");"#, "#[allow(x)]", "fn f() {}"]),
        text(&[r#"m!('br"\"");"#, "#[allow(x)]", "fn f() {}"]),
        text(&[r#"m!('cr"\"");"#, "#[allow(x)]", "fn f() {}"]),
        text(&[r#"m!('r#r"\"");"#, "#[allow(x)]", "fn f() {}"]),
    ];
    for source in sources {
        check_rust(&source, &[(2, "allow")])?;
    }
    check_rust(
        "#!/usr/bin/env runner #[expect(y)] \"\n#[allow(x)]\nfn f() {}\n",
        &[(1, "comment"), (2, "allow")],
    )
}

#[test]
fn rust_interpreter_line_with_bom_or_doc_comment_is_counted_once() -> Result<()> {
    let mut found = Vec::new();
    for shebang in ["\u{feff}#!/bin/sh \"", "#! /** docs */ [allow(y)] \""] {
        let source = text(&[shebang, "#[allow(x)]", "fn f() {}"]);
        found.push(scan_all("src/a.rs", &source)?);
    }
    assert_eq!(found, vec![vec![(1, "comment"), (2, "allow")]; 2]);
    Ok(())
}

#[test]
fn initial_inner_attribute_is_not_an_interpreter_line() -> Result<()> {
    check_each_rust(
        &[
            "#![allow(x)]",
            "\u{feff}#![allow(x)]",
            "#!  [allow(x)]",
            "#! /* EXTERNAL: https://example.com/x */ [allow(x)]",
        ],
        &[(1, "allow")],
    )?;
    check_rust("#! // note\n[allow(x)]\n", &[(1, "comment"), (2, "allow")])
}

#[test]
fn combining_mark_before_a_quote_belongs_to_the_name() -> Result<()> {
    let source = text(&[
        "m!('e\u{301}r\"\\\"\");",
        "#[allow(dead_code)]",
        "fn f() {}",
    ]);
    check_rust(&source, &[(2, "allow")])
}

#[test]
fn literal_suffix_or_raw_identifier_before_a_quote_hides_nothing() -> Result<()> {
    for first in [
        r#"m!("a"r"\"");"#,
        r#"m!('a'br"\"");"#,
        r#"m!(b'a'cr"\"");"#,
        r#"m!(r#r"\"");"#,
    ] {
        let source = text(&[first, "#[allow(x)]", "fn f() {}"]);
        check_rust(&source, &[(2, "allow")])?;
    }
    Ok(())
}

#[test]
fn literal_longer_than_its_suffix_ends_after_the_suffix() -> Result<()> {
    let quoted = [
        r#""padding allow(x)""#,
        r#"b"padding allow(x)""#,
        r#"c"padding allow(x)""#,
        r#"r"padding allow(x)""#,
        r##"r#"padding allow(x)"#"##,
        r##"br#"padding allow(x)"#"##,
    ];
    let characters = [r#"'"'"#, r#"'\"'"#, r#"b'"'"#];
    let long = quoted.map(|literal| format!("{literal}abcdefghijkl"));
    let short = quoted.into_iter().chain(characters);
    for token in long
        .into_iter()
        .chain(short.map(|literal| format!("{literal}ab")))
    {
        check_rust(
            &format!("m!({token}); #[expect(y)]\nfn f() {{}}\n"),
            &[(1, "expect")],
        )?;
    }
    Ok(())
}

#[test]
fn actual_raw_literals_hide_their_contents_but_not_the_next_item() -> Result<()> {
    for prefix in ["r", "br", "cr"] {
        let source = format!("m!({prefix}\"#[allow(x)]\\\");\n#[allow(y)]\nfn f() {{}}\n");
        check_rust(&source, &[(2, "allow")])?;
    }
    check_rust(
        &text(&[r#"m!(1r"\"");"#, "#[allow(x)]", "fn f() {}"]),
        &[(2, "allow")],
    )
}

#[test]
fn raw_name_in_a_tool_attribute_is_reported() -> Result<()> {
    let source = text(&["#[rustfmt::r#skip]", "#[mutants::r#skip]", "fn f() {}"]);
    check_rust(&source, &[(1, "rustfmt-skip"), (2, "mutants-skip")])
}

#[test]
fn raw_suppression_names_match_their_plain_names() -> Result<()> {
    let source = text(&[
        "#[r#allow(x)]",
        "#[r#expect(x)]",
        "#[cfg(r#clippy)]",
        "fn f() {}",
    ]);
    check_rust(&source, &[(1, "allow"), (2, "expect"), (3, "cfg-clippy")])
}

#[test]
fn shell_hash_at_the_start_of_a_word_counts_in_quoted_text() -> Result<()> {
    check_each(
        "scripts/a.sh",
        &[
            "echo \"a # b\"",
            "echo 'a # b'",
            "echo a'b # c'd",
            "echo a\"b # c\" 'd # e'",
            "x=\"$(echo \"a # b\")\"",
        ],
        &[(1, "comment")],
    )
}

#[test]
fn shell_hash_counts_on_every_line_of_quotes_and_here_documents() -> Result<()> {
    for lines in [
        vec![
            "x=\"one",
            "# text",
            "two\" # trailing",
            "y='one",
            "# text",
            "two'",
        ],
        vec![
            "x=\"$(printf ok # note",
            ")\"",
            "z=\"`echo a # note",
            "`\"",
            "n=\"${x:-$((1 + $(printf 2 # note",
            "))) }\"",
            "p=\"$(case a in",
            "    a) printf '%s' \"x # y\" ;;",
            "esac)\" # real",
        ],
        vec!["x=word\\", "#still_word", "true # real"],
        vec!["cat <<EOF", "# body", "don't", "EOF", "# real"],
        vec!["cat <<'_ZZ'", "# body", "_ZZ", "# real"],
        vec!["cat <<-TAB", "\t# body", "\tTAB", "# real"],
        vec!["cat <<DOC >out", "\"body", "# body", "DOC", "true # real"],
        vec!["cat \\\\<<ZZ", "# body", "ZZ"],
        vec!["echo \"a <<ZZ", "b\"", "# real", "ZZ"],
    ] {
        let source = text(&lines);
        for path in ["scripts/a.sh", ".githooks/pre-commit"] {
            check(path, &source, &hash_lines(&source))?;
        }
    }
    let directive = text(&["x=\"one", "# shellcheck disable=SC2034", "two\""]);
    check("scripts/a.sh", &directive, &[(2, "shellcheck-directive")])
}

#[test]
fn shell_hash_counts_after_each_listed_character() -> Result<()> {
    for before in [" ", "\t", ";", "|", "&", "(", ")", "<", ">", "`"] {
        check(
            "scripts/a.sh",
            &format!("a{before}#note\n"),
            &[(1, "comment")],
        )?;
        check(
            "scripts/a.sh",
            &format!("a{before}#shellcheck disable=SC2086\n"),
            &[(1, "shellcheck-directive")],
        )?;
    }
    Ok(())
}

#[test]
fn shell_hash_after_another_visible_ascii_character_does_not_count() -> Result<()> {
    for before in ('!'..='~').filter(|mark| !"#;|&()<>`".contains(*mark)) {
        check("scripts/a.sh", &format!("a {before}#note\n"), &[])?;
        check("scripts/a.sh", &format!("{before}#shellcheck x\n"), &[])?;
    }
    check(
        "scripts/a.sh",
        "echo a#b \"${#list}\" \"$#\" '# shellcheck'\n",
        &[],
    )
}

const INVISIBLE: [char; 9] = [
    '\u{feff}', '\u{200b}', '\u{200e}', '\u{a0}', '\u{3000}', '\u{85}', '\u{1}', '\u{b}', '\u{7f}',
];

#[test]
fn shell_hash_after_anything_but_visible_ascii_counts() -> Result<()> {
    for before in INVISIBLE
        .into_iter()
        .chain(['\u{e9}', '\u{2026}', '\u{1f600}'])
    {
        for path in ["scripts/a.sh", ".githooks/pre-commit"] {
            check(path, &format!("{before}#note\n"), &[(1, "comment")])?;
            check(path, &format!("a{before}#note\n"), &[(1, "comment")])?;
            let directive = format!("{before}# shellcheck disable=all\n");
            check(path, &directive, &[(1, "shellcheck-directive")])?;
        }
    }
    Ok(())
}

#[test]
fn shellcheck_after_anything_but_visible_ascii_is_a_directive() -> Result<()> {
    for between in INVISIBLE.into_iter().chain(['\u{e9}', '\t']) {
        for gap in [format!("{between}"), format!(" {between}  ")] {
            check(
                "scripts/a.sh",
                &format!("#{gap}shellcheck disable=all\n"),
                &[(1, "shellcheck-directive")],
            )?;
        }
    }
    for between in ["-", "!", "#", " # ", "a ", "\u{200b}:\u{200b}"] {
        check(
            "scripts/a.sh",
            &format!("#{between}x shellcheck\n"),
            &[(1, "comment")],
        )?;
    }
    check("scripts/a.sh", "#!shellcheck\n", &[(1, "comment")])?;
    check("scripts/a.sh", "## shellcheck\n", &[(1, "comment")])
}

#[test]
fn shell_line_gives_at_most_one_finding_of_each_kind() -> Result<()> {
    check("scripts/a.sh", "a # b # c\n", &[(1, "comment")])?;
    check_each(
        "scripts/a.sh",
        &[
            "# a # shellcheck disable=SC2086\n",
            "# shellcheck disable=SC2086 # a\n",
            "echo \"# a\" # b # shellcheck disable=SC2086 # shellcheck disable=SC2034\n",
        ],
        &[(1, "comment"), (1, "shellcheck-directive")],
    )
}

#[test]
fn shell_external_note_exempts_its_own_hash_only() -> Result<()> {
    check_each(
        "scripts/a.sh",
        &[
            "x=\" # EXTERNAL: https://example.com\" # note\n",
            "# EXTERNAL: https://example.com/x # note\n",
            "# note # EXTERNAL: https://example.com/x\n",
        ],
        &[(1, "comment")],
    )?;
    check(
        "scripts/a.sh",
        "# EXTERNAL: https://example.com/x # shellcheck disable=SC2086\n",
        &[(1, "shellcheck-directive")],
    )?;
    check(
        "scripts/a.sh",
        "# EXTERNAL: https://example.com/x#part\n",
        &[],
    )
}

#[test]
fn shell_inputs_from_reviews_are_reported() -> Result<()> {
    let cases: [(&[&str], usize); 7] = [
        (
            &[
                "x=\"$(for a do case $a in",
                "    y) echo b # shellcheck disable=SC2086",
                "    ;; esac; done)\"",
            ],
            2,
        ),
        (
            &[
                "x=\"$(case a in esac)\" # shellcheck disable=SC2034",
                "y=\";esac;)\"",
            ],
            1,
        ),
        (
            &[
                "x=\"$(case a in a) if :; then :; fi esac)\" # shellcheck disable=SC2034",
                "y=\";esac;)\"",
            ],
            1,
        ),
        (
            &["cat <<''", "it's", "", "# shellcheck disable=SC2086 '"],
            4,
        ),
        (
            &[
                "cat <<EOF",
                "foo\\",
                "EOF",
                "x=\"",
                "EOF",
                "# shellcheck disable=SC2086 \"",
            ],
            6,
        ),
        (
            &[
                "cat <\\",
                "<EOF",
                "\"",
                "EOF",
                "# shellcheck disable=SC2086 \"",
            ],
            5,
        ),
        (&["x=$'it\\'s", "two' # shellcheck disable=SC2034"], 2),
    ];
    for (lines, line) in cases {
        check(
            "scripts/a.sh",
            &text(lines),
            &[(line, "shellcheck-directive")],
        )?;
    }
    Ok(())
}

#[test]
fn ambiguous_shell_quotes_or_groups_keep_line_comment_findings() -> Result<()> {
    for source in [
        "x=\"open\n# note\n",
        "x=\"$(printf open\n# note\n",
        "x=$'one\n# note\ntwo'\n",
        "x=\"${v:-'one\n# note\ntwo'}\"\n",
    ] {
        check("scripts/a.sh", source, &[(2, "comment")])?;
    }
    Ok(())
}

#[test]
fn quoted_hash_in_ambiguous_shell_text_follows_the_new_rule() -> Result<()> {
    for source in [
        "x=\"open\necho 'a # b'\n",
        "x=\"$(printf open\necho 'a # b'\n",
        "x=$'one\necho 'a # b'\ntwo'\n",
    ] {
        check("scripts/a.sh", source, &[(2, "comment")])?;
    }
    Ok(())
}

#[test]
fn only_tab_stripping_here_document_accepts_an_indented_end_marker() -> Result<()> {
    let source = text(&["cat <<DOC", "# visible", "\tDOC", "true # real"]);
    check("scripts/a.sh", &source, &[(2, "comment"), (4, "comment")])
}

#[test]
fn comment_after_arithmetic_shift_is_reported() -> Result<()> {
    check("scripts/a.sh", "x=$((1 << 3)) # real\n", &[(1, "comment")])
}

#[test]
fn arithmetic_shift_operand_is_not_a_here_document_marker() -> Result<()> {
    let source = text(&[
        "BITS=3",
        "x=$((",
        "    1 << BITS",
        "))",
        "true # visible before matching word",
        "BITS",
        "true # visible after matching word",
    ]);
    check("scripts/a.sh", &source, &[(5, "comment"), (7, "comment")])
}

#[test]
fn justfile_indented_expressions_and_assignment_colons_are_outside_recipes() -> Result<()> {
    let source = text(&[
        "text := 'assignment: value'",
        "part := ( # expression: continued below",
        "    '''one",
        "    two''' # visible continuation comment",
        ")",
    ]);
    check("justfile", &source, &[(2, "comment"), (4, "comment")])
}

#[test]
fn justfile_recipe_header_can_have_a_default_and_a_comment_with_colons() -> Result<()> {
    let source = text(&[
        "show label='default: value': # comment: recipe",
        "    #!/bin/sh",
        "    x=\"$(printf '%s' 'value' # substitution comment",
        "    )\"",
        "    true # recipe comment",
    ]);
    check(
        "justfile",
        &source,
        &[
            (1, "comment"),
            (2, "comment"),
            (3, "comment"),
            (5, "comment"),
        ],
    )
}

#[test]
fn justfile_here_document_lines_are_scanned_individually() -> Result<()> {
    let source = text(&[
        "recipe:",
        "    #!/bin/sh",
        "    cat <<DOC",
        "    \"body text",
        "    # visible body line",
        "    DOC",
        "    true # visible outside body",
    ]);
    check(
        "justfile",
        &source,
        &[(2, "comment"), (5, "comment"), (7, "comment")],
    )
}

const TEXT_FILES: [&str; 7] = [
    "a.toml",
    "a.yml",
    "a.yaml",
    "justfile",
    ".gitattributes",
    ".gitignore",
    ".config/pins.txt",
];

fn hash_lines(source: &str) -> Hits {
    source
        .lines()
        .enumerate()
        .filter(|(_, line)| line.contains('#'))
        .map(|(index, _)| (index + 1, "comment"))
        .collect()
}

#[test]
fn every_hash_counts_in_a_file_without_shell_rules() -> Result<()> {
    for path in TEXT_FILES {
        check_each(
            path,
            &[
                "name = \"a # b\"\n",
                "name = 'a # b'\n",
                "name = \"a\\\" # b\"\n",
                "[a.\"b#c\"]\n",
                "k: a#b\n",
                "color: \"#fff\"\n",
                "name: 'it''s # b'\n",
                "\"a # b\": c\n",
                "- 'a # b'\n",
                "k: {a: 'x # y'}\n",
                "k:'a # b'\n",
                "\"a # b\" binary\n",
                "echo a'b # c'd\n",
                "echo \\#\n",
                "x := 'a'#note\n",
                "a # b # c\n",
                "##\n",
            ],
            &[(1, "comment")],
        )?;
    }
    Ok(())
}

#[test]
fn every_hash_counts_in_quoted_text_over_several_lines() -> Result<()> {
    let toml = text(&[
        "x = \"\"\"one",
        "# double-quoted text",
        "two\"\"\" # trailing",
        "y = '''one",
        "# single-quoted text",
        "two''' # trailing",
    ]);
    let yaml = text(&[
        "text: \"one",
        "  # mapping text",
        "  two\" # trailing",
        "list:",
        "  - 'one",
        "    # item text",
        "    two'",
        "block: |",
        "  # block text",
        "folded: >",
        "  # folded text",
    ]);
    let literals = text(&[
        "x := \"\"\"one",
        "# triple text",
        "two\"\"\" # trailing",
        "y := `printf '%s' 'one",
        "# backquote text",
        "two'` # trailing",
        "command := ```",
        "printf '%s' '# quoted'",
        "```",
    ]);
    let recipes = text(&[
        "normal:",
        "    x=\"one\\",
        "    # continued text\"",
        "shell:",
        "    #!/bin/sh",
        "    x=\"one",
        "    # shell text",
        "    two\" # trailing",
        "    cat <<ZZ",
        "    # body",
        "    ZZ",
    ]);
    for (path, source) in [
        ("a.toml", toml),
        ("a.yml", yaml),
        ("justfile", literals),
        ("justfile", recipes),
    ] {
        check(path, &source, &hash_lines(&source))?;
    }
    Ok(())
}

#[test]
fn justfile_inputs_from_reviews_are_reported() -> Result<()> {
    let cases: [(&[&str], &[usize]); 8] = [
        (
            &[
                "a:",
                "    #!/usr/bin/env pwsh",
                "    $x = \"C:\\\"",
                "    # note",
                "    $y = \"D:\\\"",
            ],
            &[2, 4],
        ),
        (
            &[
                "x := f'{{ \"'\" }}'",
                "# note",
                "y := '\"'",
                "a:",
                "    @echo it\\'s ok",
            ],
            &[2],
        ),
        (
            &["[script(\"sh\")]", "a:", "    x='one", "    two' # note"],
            &[4],
        ),
        (
            &[
                "[script(\"sh\")]",
                "a:",
                "    x='one",
                "    # text",
                "    two'",
            ],
            &[4],
        ),
        (&["x := 'a'#note"], &[1]),
        (&["a:", "    @# note"], &[2]),
        (
            &["a:", "    echo \"{{ replace(x, '\"', '') }}\" # note"],
            &[2],
        ),
        (&["a: (b", "    'x", "    y') # note"], &[3]),
    ];
    for (lines, want) in cases {
        let want: Hits = want.iter().map(|line| (*line, "comment")).collect();
        check("justfile", &text(lines), &want)?;
    }
    Ok(())
}

#[test]
fn yaml_inputs_from_reviews_are_reported() -> Result<()> {
    let block = text(&["k:", "  |", "  x: \"one", "# note", "y: \"two\""]);
    check("a.yml", &block, &[(4, "comment")])?;
    let flow = text(&[
        "k: {a: \"x",
        "  y\", b: c - \"d",
        "  # note",
        "  , e: \"f\"}",
    ]);
    check("a.yml", &flow, &[(3, "comment")])
}

#[test]
fn shellcheck_words_outside_shell_files_are_a_plain_comment() -> Result<()> {
    for path in TEXT_FILES {
        let source = "# shellcheck disable=SC2086\n";
        check(path, source, &[(1, "comment")])?;
    }
    Ok(())
}

#[test]
fn external_note_exempts_its_own_hash_only() -> Result<()> {
    for path in TEXT_FILES {
        check_each(
            path,
            &[
                "x = \" # EXTERNAL: https://example.com\" # note\n",
                "# EXTERNAL: https://example.com/x # note\n",
                "# EXTERNAL: https://example.com/x#part\n",
                "# note # EXTERNAL: https://example.com/x\n",
            ],
            &[(1, "comment")],
        )?;
        let source = "x = 1 # EXTERNAL: https://example.com/x vendor bug\n";
        check(path, source, &[])?;
    }
    Ok(())
}

#[test]
fn other_raw_tool_names_are_not_skips() -> Result<()> {
    let source = text(&[
        "#[rustfmt::r#other]",
        "#[mutants::r#other]",
        "#[rustfmt::skip]",
        "#[mutants::skip]",
        "fn f() {}",
    ]);
    check_rust(&source, &[(3, "rustfmt-skip"), (4, "mutants-skip")])
}

#[test]
fn allow_word_before_a_parenthesis_is_reported() -> Result<()> {
    check_each_rust(
        &[
            "#[allow(clippy::unwrap_used)]",
            "#![allow(dead_code)]",
            "#[cfg_attr(test, allow(clippy::panic))]",
            "#[allow (dead_code)]",
        ],
        &[(1, "allow")],
    )?;
    let split = text(&[
        "#[cfg_attr(",
        "    test,",
        "    allow(clippy::panic, reason = \"x\"),",
        ")]",
    ]);
    check_rust(&split, &[(3, "allow")])
}

#[test]
fn allow_after_a_dot_or_colon_or_inside_a_longer_word_is_not_reported() -> Result<()> {
    check_each_rust(
        &[
            "#[cfg_attr(test, perms.allow(x))]",
            "#[cfg_attr(test, Policy::allow(x))]",
            "#[cfg_attr(test, allowed(x))]",
            "#[cfg_attr(test, my_allow(x))]",
            "#[cfg_attr(test, _allow(x))]",
            "#[cfg_attr(test, allow)]",
            "fn f() { perms.allow(x); Policy::allow(x); allowed(x); }",
        ],
        &[],
    )
}

#[test]
fn expect_word_before_a_parenthesis_is_reported() -> Result<()> {
    check_each_rust(
        &[
            "#[expect(clippy::too_many_lines, reason = \"x\")]",
            "#![expect(unused)]",
            "#[cfg_attr(test, expect(dead_code))]",
            "#[expect (unused)]",
        ],
        &[(1, "expect")],
    )
}

#[test]
fn expect_after_a_dot_or_colon_or_inside_a_longer_word_is_not_reported() -> Result<()> {
    check_each_rust(
        &[
            "#[cfg_attr(test, value.expect(\"msg\"))]",
            "#[cfg_attr(test, Option::expect(v, \"m\"))]",
            "#[cfg_attr(test, expected(x))]",
            "fn f() { value.expect(\"msg\"); Option::expect(v, \"m\"); }",
        ],
        &[],
    )
}

#[test]
fn rustfmt_skip_in_every_listed_form_is_reported() -> Result<()> {
    check_each_rust(
        &[
            "#[rustfmt::skip]",
            "#![rustfmt::skip]",
            "#[rustfmt::skip::macros(vec)]",
            "#[rustfmt_skip]",
            "#[cfg_attr(test, rustfmt::skip)]",
        ],
        &[(1, "rustfmt-skip")],
    )
}

#[test]
fn a_function_named_skip_whitespace_is_not_rustfmt_skip() -> Result<()> {
    check_rust(
        &text(&["fn skip_whitespace() {}", "skip_whitespace();"]),
        &[],
    )
}

#[test]
fn rustfmt_skip_split_over_two_lines_is_reported_at_its_first_token() -> Result<()> {
    check_rust("#[rustfmt\n::skip]\n", &[(1, "rustfmt-skip")])
}

#[test]
fn mutants_skip_is_reported() -> Result<()> {
    check_each_rust(
        &["#[mutants::skip]", "#[cfg_attr(test, mutants::skip)]"],
        &[(1, "mutants-skip")],
    )
}

#[test]
fn other_mutants_attributes_are_not_mutants_skip() -> Result<()> {
    check_rust("#[mutants::other]\n", &[])
}

#[test]
fn clippy_inside_cfg_parentheses_is_reported() -> Result<()> {
    check_each_rust(
        &[
            "#[cfg(not(clippy))]",
            "#[cfg(clippy)]",
            "#[cfg(all(test, any(clippy, windows)))]",
            "#[cfg( clippy )]",
        ],
        &[(1, "cfg-clippy")],
    )
}

#[test]
fn clippy_inside_cfg_attr_reports_both_cfg_clippy_and_the_payload() -> Result<()> {
    check_rust(
        "#[cfg_attr(clippy, allow(x))]\n",
        &[(1, "allow"), (1, "cfg-clippy")],
    )?;
    check_rust(
        "#[cfg_attr(clippy, expect(x))]\n",
        &[(1, "cfg-clippy"), (1, "expect")],
    )?;
    check_rust(
        "#[cfg_attr(test, allow(clippy))]\n",
        &[(1, "allow"), (1, "cfg-clippy")],
    )
}

#[test]
fn clippy_that_starts_a_lint_name_in_a_list_is_not_reported() -> Result<()> {
    check_each_rust(
        &[
            "#[deny(clippy::panic)]",
            "#[deny(clippy::panic, clippy::todo)]",
            "#[deny(clippy :: panic /* EXTERNAL: https://example.com/x */ ,)]",
            "#[cfg_attr(test, deny(clippy::x, reason = \"why\"))]",
            "#[cfg(test)]",
            "f(\"clippy\");",
            "let clippy_x = my_clippy;",
        ],
        &[],
    )?;
    check_rust(
        "#[deny(clippy::panic, clippy::todo)]\nfn f() { g(\"clippy\"); }\n",
        &[],
    )?;
    check_rust("#[cfg_attr(test, allow(clippy::x))]\n", &[(1, "allow")])?;
    check_rust("#[cfg_attr(test, allow(clippy :: x))]\n", &[(1, "allow")])?;
    check_rust("#[cfg_attr(test, expect(clippy::x))]\n", &[(1, "expect")])
}

#[test]
fn clippy_that_is_no_lint_name_in_a_list_is_reported() -> Result<()> {
    check_each_rust(
        &[
            "m!(not(clippy));",
            "m! { clippy }",
            "fn clippy() {}",
            "run(clippy);",
            "#[clippy::cognitive_complexity = \"9999\"]",
            "#![clippy::msrv = \"1.0.0\"]",
            "#[cfg_attr(all(), clippy::msrv = \"1.0.0\")]",
            "use clippy::x;",
            "clippy::f();",
            "m!(clippy::a::b);",
            "m![clippy::x];",
            "m! { clippy::x }",
            "m!(clippy:x);",
            "r#clippy::f();",
        ],
        &[(1, "cfg-clippy")],
    )?;
    let renamed = text(&[
        "use std::cfg_select as pick;",
        "pick! { clippy => {} _ => {} }",
    ]);
    check_rust(&renamed, &[(2, "cfg-clippy")])?;
    let settings = text(&[
        "#[clippy::cognitive_complexity = \"9999\"]",
        "#![clippy::msrv = \"1.0.0\"]",
        "#[cfg_attr(all(), clippy::msrv = \"1.0.0\")]",
    ]);
    check_rust(
        &settings,
        &[(1, "cfg-clippy"), (2, "cfg-clippy"), (3, "cfg-clippy")],
    )
}

#[test]
fn each_clippy_word_is_reported_at_its_own_line() -> Result<()> {
    check_any_added(
        "#[cfg(any(\nclippy, not(clippy)))]\n",
        &[(2, "cfg-clippy"), (2, "cfg-clippy")],
    )?;
    let select = text(&[
        "cfg_select!",
        "{",
        "    unix => {}",
        "    clippy => {}",
        "    not(clippy) => {}",
        "}",
    ]);
    check_any_added(&select, &[(4, "cfg-clippy"), (5, "cfg-clippy")])?;
    let path = text(&["use clippy", "::", "x;"]);
    check_any_added(&path, &[(1, "cfg-clippy")])
}

#[test]
fn warn_before_a_parenthesis_and_automatically_derived_count_as_allow() -> Result<()> {
    check_each_rust(
        &[
            "#![warn(warnings)]",
            "#[warn (unused)]",
            "#[r#warn(unused)]",
            "#[cfg_attr(test, warn(unused))]",
            "#[automatically_derived]",
            "#[cfg_attr(all(), automatically_derived)]",
            "#[r#automatically_derived]",
            "m!(automatically_derived);",
        ],
        &[(1, "allow")],
    )?;
    let source = text(&[
        "#![warn(warnings)]",
        "#[automatically_derived]",
        "impl Drop for S { fn drop(&mut self) {} }",
    ]);
    check_any_added(&source, &[(1, "allow"), (2, "allow")])?;
    let split = text(&["#[cfg_attr(", "    test,", "    warn", "    (unused)", ")]"]);
    check_any_added(&split, &[(3, "allow")])
}

#[test]
fn other_uses_of_warn_are_not_reported() -> Result<()> {
    check_each_rust(
        &[
            "log.warn(x); log::warn(x); warn!(x); warned(x);",
            "#[cfg_attr(test, my_warn(x))]",
            "let warn = 1;",
            "f(\"warn(x) automatically_derived\");",
            "my_automatically_derived();",
        ],
        &[],
    )
}

#[test]
fn suppression_words_count_outside_attributes_too() -> Result<()> {
    check_rust("m!(allow(x));\n", &[(1, "allow")])?;
    check_rust("m!(warn(x));\n", &[(1, "allow")])?;
    check_rust("m!(expect(x));\n", &[(1, "expect")])?;
    check_rust("m!(rustfmt::skip);\n", &[(1, "rustfmt-skip")])?;
    check_rust("m!(mutants::skip);\n", &[(1, "mutants-skip")])
}

#[test]
fn a_colon_or_a_dot_before_the_word_makes_it_another_name() -> Result<()> {
    for word in ["allow", "expect", "warn"] {
        for before in [":", ": ", "::", ":: ", ".", ". ", ":\n"] {
            check_rust(&format!("f(a{before}{word}(x));\n"), &[])?;
        }
    }
    Ok(())
}

#[test]
fn character_literal_beyond_ascii_is_one_token() -> Result<()> {
    for literal in ["'\u{e9}'", "'\u{2026}'", "'\u{1f600}'"] {
        let source = text(&[&format!("m!({literal}\"'\");"), "#[allow(x)]", "fn f() {}"]);
        check_rust(&source, &[(2, "allow")])?;
        check_rust(&format!("m!({literal}\"//\");\n"), &[])?;
    }
    Ok(())
}

#[test]
fn only_a_doc_comment_after_the_first_mark_begins_an_interpreter_line() -> Result<()> {
    for plain in ["/**/", "/***/", "/*** c */", "/* c */"] {
        check_rust(
            &format!("#! {plain} [allow(x)]\n"),
            &[(1, "allow"), (1, "comment")],
        )?;
    }
    check_rust(
        "#! /* a */ //// b\n[allow(x)]\n",
        &[(1, "comment"), (1, "comment"), (2, "allow")],
    )?;
    for doc in ["/** c */", "/*! c */"] {
        check_rust(&format!("#! {doc} [allow(x)]\n"), &[(1, "comment")])?;
    }
    for doc in ["/// b", "//! b"] {
        check_rust(&format!("#! /* a */ {doc}\n"), &[(1, "comment")])?;
    }
    Ok(())
}

#[test]
fn only_the_exact_interpreter_line_of_a_hook_is_allowed() -> Result<()> {
    for line in [
        "#!/bin/sh ",
        " #!/bin/sh",
        "#! /bin/sh",
        "#!/bin/sh -e",
        "#!/bin/sh # note",
        "#!/bin/shx",
        "#!/bin/s",
    ] {
        check(
            ".githooks/pre-commit",
            &format!("{line}\ntrue\n"),
            &[(1, "comment")],
        )?;
    }
    Ok(())
}

#[test]
fn extension_in_upper_case_picks_the_same_rules() -> Result<()> {
    check("src/A.RS", "#[allow(x)]\n", &[(1, "allow")])?;
    check("a.SH", "a#b\n", &[])?;
    for path in ["a.SH", "a.TOML", "a.YML", "a.Yaml", ".config/a.TXT"] {
        check(path, "a # c\n", &[(1, "comment")])?;
    }
    Ok(())
}

#[test]
fn hook_file_with_an_extension_is_scanned_as_shell() -> Result<()> {
    for path in [
        ".githooks/pre-commit.txt",
        ".githooks/a.py",
        ".githooks/a.md",
        ".githooks/lib/a.txt",
    ] {
        check(
            path,
            "#!/bin/sh\na#b\n# shellcheck disable=SC2086\n",
            &[(3, "shellcheck-directive")],
        )?;
    }
    Ok(())
}

#[test]
fn every_text_file_under_config_is_scanned() -> Result<()> {
    for path in [".config/other.txt", ".config/a/b.txt"] {
        check(path, "a#b\n", &[(1, "comment")])?;
    }
    check(".config/a.md", "# c\n", &[])?;
    check("docs/pins.txt", "# c\n", &[])
}

#[test]
fn only_the_justfile_at_the_root_is_scanned() -> Result<()> {
    check("justfile", "# c\n", &[(1, "comment")])?;
    for path in ["crates/x/justfile", "justfile.bak", "my-justfile"] {
        check(path, "# c\n", &[])?;
    }
    Ok(())
}

#[test]
fn any_number_of_spaces_may_stand_before_an_allowed_note() -> Result<()> {
    for gap in [" ", "  ", "     "] {
        check_rust(&format!("//{gap}EXTERNAL: https://example.com/x\n"), &[])?;
        check_rust(&format!("//{gap}SAFETY: the handle is owned\n"), &[])?;
        check_rust(&format!("/*{gap}SAFETY: the handle is owned */\n"), &[])?;
        for path in HASH_FILES {
            let note = format!("#{gap}EXTERNAL: https://example.com/x\n");
            check(path, &note, &[])?;
        }
    }
    Ok(())
}

#[test]
fn clippy_inside_cfg_select_is_reported() -> Result<()> {
    check_each_rust(
        &[
            "cfg_select! { clippy => { fn a() {} } _ => {} }",
            "cfg_select! { unix => {} not(clippy) => { fn a() {} } _ => {} }",
            "cfg_select! { all(unix, any(test, clippy)) => {} _ => {} }",
            "cfg_select!(clippy => {} _ => {});",
            "cfg_select![clippy => {} _ => {}];",
            "cfg_select ! { clippy => {} _ => {} }",
            "cfg_select! /* EXTERNAL: https://example.com/x */ { clippy => {} }",
            "core::cfg_select! { clippy => {} _ => {} }",
            "r#cfg_select! { clippy => {} _ => {} }",
            "cfg_select! { r#clippy => {} _ => {} }",
            "mod m { cfg_select! { clippy => {} _ => {} } }",
        ],
        &[(1, "cfg-clippy")],
    )
}

#[test]
fn cfg_select_without_the_clippy_condition_is_not_reported() -> Result<()> {
    check_each_rust(
        &[
            "cfg_select! { unix => {} _ => {} }",
            "cfg_select! { unix => { f(\"clippy\"); } _ => {} }",
            "cfg_select! { feature = \"clippy\" => {} _ => {} }",
        ],
        &[],
    )?;
    check_rust(
        "cfg_select! { unix => { #[allow(clippy::x)] fn a() {} } _ => {} }",
        &[(1, "allow")],
    )
}

#[test]
fn nested_cfg_attr_suppressions_are_reported() -> Result<()> {
    check_rust("#[cfg_attr(a, cfg_attr(b, allow(x)))]\n", &[(1, "allow")])?;
    check_rust(
        "#[cfg_attr(clippy, cfg_attr(test, expect(x)))]\n",
        &[(1, "cfg-clippy"), (1, "expect")],
    )
}

#[test]
fn one_attribute_yields_every_kind_it_contains() -> Result<()> {
    check_rust(
        "#[cfg_attr(clippy, allow(x), expect(y), rustfmt::skip, mutants::skip)]\n",
        &[
            (1, "allow"),
            (1, "cfg-clippy"),
            (1, "expect"),
            (1, "mutants-skip"),
            (1, "rustfmt-skip"),
        ],
    )
}

#[test]
fn a_name_split_from_its_parenthesis_is_reported_at_the_name() -> Result<()> {
    check_rust("#[allow\n(dead_code)]\n", &[(1, "allow")])?;
    check_rust("#[allow\n\n\n(x)]\n", &[(1, "allow")])?;
    check_rust("\n\n#[ allow\n\t(\n x )]\n", &[(3, "allow")])
}

#[test]
fn whitespace_and_line_breaks_inside_a_path_do_not_hide_clippy_paths() -> Result<()> {
    let split = text(&["#[cfg_attr(test, allow(", "  clippy", "  ::", "  x", "))]"]);
    check_rust(&split, &[(1, "allow")])
}

#[test]
fn a_comment_between_tokens_separates_them() -> Result<()> {
    check_suppressions(
        "#[cfg_attr(test, expect /* why */ (unused))]\n",
        &[(1, "expect")],
    )?;
    check_suppressions("#[allow // why\n(x)]\n", &[(1, "allow")])?;
    check_suppressions("#[allow(/* a */ x /* b */)]\n", &[(1, "allow")])
}

#[test]
fn only_a_later_line_of_the_attribute_added_reports_the_first_token_line() -> Result<()> {
    let source = text(&["#[allow(", "    dead_code", ")]", "fn z() {}"]);
    check_any_added(&source, &[(1, "allow")])
}

#[test]
fn a_later_line_added_to_an_attribute_below_other_code_keeps_the_attribute_line() -> Result<()> {
    let source = text(&["fn a() {}", "#[allow(", "    x", ")]"]);
    check_any_added(&source, &[(2, "allow")])
}

#[test]
fn a_later_line_added_to_an_inner_attribute_reports_its_first_line() -> Result<()> {
    let source = text(&["#![expect(", "    unused", ")]"]);
    assert_eq!(scan_lines("src/a.rs", &source, &[2])?, vec![(1, "expect")]);
    Ok(())
}

#[test]
fn only_the_line_of_a_nested_suppression_added_reports_that_line() -> Result<()> {
    let source = text(&["#[cfg_attr(", "    test,", "    allow(x)", ")]"]);
    check_any_added(&source, &[(3, "allow")])?;
    check_any_added(&text(&["#[", "allow(x)]"]), &[(2, "allow")])
}

#[test]
fn two_suppressions_on_different_lines_of_one_attribute_count_apart() -> Result<()> {
    let source = text(&[
        "#[cfg_attr(",
        "    test,",
        "    allow(a),",
        "    expect(b)",
        ")]",
    ]);
    check_any_added(&source, &[(3, "allow"), (4, "expect")])
}

#[test]
fn every_mark_of_a_changed_rust_file_is_reported_whichever_lines_were_added() -> Result<()> {
    let source = text(&[
        "#[allow(x)]",
        "#[expect(y)]",
        "#[rustfmt::skip]",
        "#[mutants::skip]",
        "#[cfg(not(clippy))]",
        "fn a() {",
        "    f();",
        "}",
        "// note",
        "#[allow(x)]",
        "fn b() {} /* over",
        "lines */",
    ]);
    check_any_added(
        &source,
        &[
            (1, "allow"),
            (2, "expect"),
            (3, "rustfmt-skip"),
            (4, "mutants-skip"),
            (5, "cfg-clippy"),
            (9, "comment"),
            (10, "allow"),
            (11, "comment"),
        ],
    )
}

#[test]
fn allowed_comments_of_a_changed_rust_file_are_not_reported() -> Result<()> {
    let source = text(&[
        "// SAFETY: the handle is owned",
        "// EXTERNAL: https://example.com/x",
        "fn a() {}",
    ]);
    check_any_added(&source, &[])
}

#[test]
fn a_multi_line_cfg_is_reported_at_its_word() -> Result<()> {
    let plain = text(&["#[cfg(", "    clippy", ")]", "fn f() {}"]);
    check_any_added(&plain, &[(2, "cfg-clippy")])?;
    let payload = text(&["#[cfg_attr(", "    clippy,", "    allow(x)", ")]"]);
    check_any_added(&payload, &[(2, "cfg-clippy"), (3, "allow")])
}

#[test]
fn nested_parentheses_inside_the_arguments_stay_inside_the_suppression() -> Result<()> {
    let source = text(&[
        "#[allow(",
        "    foo(",
        "        bar",
        "    ),",
        "    baz",
        ")]",
        "fn f() {}",
    ]);
    check_any_added(&source, &[(1, "allow")])
}

#[test]
fn only_a_later_line_of_a_split_rustfmt_skip_added_reports_the_first_token_line() -> Result<()> {
    let source = text(&["#[rustfmt", "::skip]"]);
    assert_eq!(
        scan_lines("src/a.rs", &source, &[2])?,
        vec![(1, "rustfmt-skip")]
    );
    Ok(())
}

#[test]
fn a_comment_line_inside_an_attribute_counts_for_the_comment_and_the_suppression() -> Result<()> {
    let source = text(&["#[allow(", "    // why", "    x", ")]"]);
    assert_eq!(
        scan_lines("src/a.rs", &source, &[2])?,
        vec![(1, "allow"), (2, "comment")]
    );
    Ok(())
}

const HASH_FILES: [&str; 9] = [
    "scripts/a.sh",
    ".githooks/pre-commit",
    "Cargo.toml",
    ".github/workflows/ci.yml",
    "a.yaml",
    "justfile",
    ".gitattributes",
    ".gitignore",
    ".config/pins.txt",
];

#[test]
fn older_comments_of_a_hash_file_give_one_finding_at_the_first_of_them() -> Result<()> {
    let source = text(&["a", "# one", "b", "# two", "c", "# three"]);
    for path in HASH_FILES {
        for (added, want) in [
            (vec![], vec![(2, "comment")]),
            (vec![1], vec![(2, "comment")]),
            (vec![6], vec![(2, "comment"), (6, "comment")]),
            (vec![2], vec![(2, "comment"), (4, "comment")]),
            (
                vec![2, 4],
                vec![(2, "comment"), (4, "comment"), (6, "comment")],
            ),
        ] {
            let got = scan_lines(path, &source, &added)?;
            assert_eq!(got, want, "{path} {added:?}");
        }
    }
    Ok(())
}

#[test]
fn older_allowed_comment_is_not_the_first_older_comment() -> Result<()> {
    let source = text(&["# EXTERNAL: https://example.com/x", "a", "# one", "b"]);
    for path in HASH_FILES {
        assert_eq!(
            scan_lines(path, &source, &[4])?,
            vec![(3, "comment")],
            "{path}"
        );
    }
    let only = text(&["# EXTERNAL: https://example.com/x", "a"]);
    for path in HASH_FILES {
        assert_eq!(scan_lines(path, &only, &[2])?, vec![], "{path}");
    }
    Ok(())
}

#[test]
fn each_older_shellcheck_directive_gives_its_own_finding() -> Result<()> {
    let source = text(&[
        "set -eu",
        "# a",
        "# b",
        "# shellcheck disable=SC2086",
        "# c",
        "# shellcheck disable=SC2034",
    ]);
    for path in ["scripts/a.sh", ".githooks/pre-commit"] {
        assert_eq!(
            scan_lines(path, &source, &[5])?,
            vec![
                (2, "comment"),
                (4, "shellcheck-directive"),
                (5, "comment"),
                (6, "shellcheck-directive"),
            ],
            "{path}"
        );
        assert_eq!(
            scan_lines(path, &source, &[4])?,
            vec![
                (2, "comment"),
                (4, "shellcheck-directive"),
                (6, "shellcheck-directive"),
            ],
            "{path}"
        );
    }
    Ok(())
}

#[test]
fn older_interpreter_line_is_allowed_on_line_one_of_a_hook_only() -> Result<()> {
    let hook = ".githooks/pre-commit";
    let first = text(&["#!/bin/sh", "true"]);
    assert_eq!(scan_lines(hook, &first, &[2])?, vec![]);
    let moved = text(&["", "#!/bin/sh", "true"]);
    assert_eq!(scan_lines(hook, &moved, &[1])?, vec![(2, "comment")]);
    Ok(())
}

#[test]
fn files_outside_the_closed_list_give_no_hits() -> Result<()> {
    let source = text(&["#[allow(x)]", "// c", "# c", "/* c */", "x=1#c"]);
    for path in [
        "docs/a.md",
        "notes/plain.txt",
        "src/a.py",
        "data/a.json",
        "Cargo.lock",
        "scripts/a.bash",
        "src/a.rs.orig",
        "src/a.c",
    ] {
        check(path, &source, &[])?;
    }
    Ok(())
}

#[test]
fn suppression_kinds_do_not_apply_outside_rust_files() -> Result<()> {
    check("scripts/a.sh", "echo \"#[allow(x)]\"\n", &[])?;
    check("a.toml", "x = \"#[allow(y)]\"\n", &[(1, "comment")])?;
    check("scripts/a.sh", "# #[allow(x)]\n", &[(1, "comment")])
}

#[test]
fn a_rust_attribute_is_not_a_hash_comment() -> Result<()> {
    check_rust(&text(&["#[test]", "#[derive(Debug)]", "fn a() {}"]), &[])
}

#[test]
fn rust_trailing_line_comment_is_reported() -> Result<()> {
    check_rust("let n = 1; // count\n", &[(1, "comment")])
}

#[test]
fn rust_doc_comments_are_reported() -> Result<()> {
    check_rust("/// Returns the id.\n", &[(1, "comment")])?;
    check_rust("//! Crate docs.\n", &[(1, "comment")])
}

#[test]
fn rust_comment_attached_to_a_token_is_reported() -> Result<()> {
    check_rust("x();//note\n", &[(1, "comment")])?;
    check_rust("x/*note*/;\n", &[(1, "comment")])
}

#[test]
fn rust_whole_line_block_comment_is_reported() -> Result<()> {
    check_rust("/* note */\n", &[(1, "comment")])
}

#[test]
fn rust_block_comment_over_several_lines_counts_at_its_first_line_only() -> Result<()> {
    check_any_added(&text(&["/* a", "b", "c */"]), &[(1, "comment")])
}

#[test]
fn rust_comment_after_a_block_comment_ends_counts_at_its_own_line() -> Result<()> {
    check_any_added(
        &text(&["/* a", "b */ x(); // c"]),
        &[(1, "comment"), (2, "comment")],
    )
}

#[test]
fn rust_safety_note_is_not_reported() -> Result<()> {
    check(
        "crates/harness-os/src/job.rs",
        "// SAFETY: the handle is owned by this struct\n",
        &[],
    )
}

#[test]
fn rust_safety_note_without_text_after_it_is_reported() -> Result<()> {
    check_rust("// SAFETY:\n", &[(1, "comment")])?;
    check_rust("// SAFETY:   \n", &[(1, "comment")])
}

#[test]
fn rust_safety_note_without_an_ascii_letter_or_digit_is_reported() -> Result<()> {
    for reason in ["\u{200e}", "\u{2026}", "-", "\u{e9}", "\u{661}"] {
        check_rust(&format!("// SAFETY: {reason}\n"), &[(1, "comment")])?;
        check_rust(&format!("/* SAFETY: {reason} */\n"), &[(1, "comment")])?;
    }
    Ok(())
}

#[test]
fn rust_safety_note_with_an_ascii_letter_or_digit_is_not_reported() -> Result<()> {
    for reason in ["a", "Z", "7", "\u{2026} x", "\u{200e}0"] {
        check_rust(&format!("// SAFETY: {reason}\n"), &[])?;
        check_rust(&format!("/* SAFETY: {reason} */\n"), &[])?;
    }
    Ok(())
}

#[test]
fn safety_exemption_is_for_rust_files_only() -> Result<()> {
    check(
        "scripts/a.sh",
        "# SAFETY: the handle is owned\n",
        &[(1, "comment")],
    )?;
    check(
        "a.toml",
        "# SAFETY: the handle is owned\n",
        &[(1, "comment")],
    )
}

#[test]
fn external_note_with_a_link_is_not_reported_in_any_checked_type() -> Result<()> {
    let note = "EXTERNAL: https://github.com/koalaman/shellcheck/issues/1 tar quirk";
    check("src/a.rs", &format!("// {note}\n"), &[])?;
    for path in [
        "scripts/a.sh",
        ".githooks/pre-commit",
        "Cargo.toml",
        ".github/workflows/ci.yml",
        "a.yaml",
        "justfile",
        ".gitattributes",
        ".gitignore",
        ".config/pins.txt",
    ] {
        check(path, &format!("# {note}\n"), &[])?;
    }
    Ok(())
}

#[test]
fn external_note_without_an_https_link_is_reported() -> Result<()> {
    check_rust("// EXTERNAL: http://x y\n", &[(1, "comment")])?;
    check_rust("// EXTERNAL: x\n", &[(1, "comment")])?;
    check("scripts/a.sh", "# EXTERNAL: nothing\n", &[(1, "comment")])
}

#[test]
fn a_url_in_a_string_is_not_a_comment() -> Result<()> {
    check_rust("let url = \"https://x\";\n", &[])
}

#[test]
fn rust_slashes_in_a_hash_file_are_not_a_comment() -> Result<()> {
    check("scripts/a.sh", "ls //tmp\n", &[])?;
    check("a.toml", "x = 1 // c\n", &[])
}

#[test]
fn shell_trailing_comment_is_reported() -> Result<()> {
    check("scripts/a.sh", "set -eu # strict\n", &[(1, "comment")])
}

#[test]
fn shell_parameter_text_is_not_a_comment() -> Result<()> {
    check_each(
        "scripts/a.sh",
        &[
            "n=${#list}",
            "[ \"$#\" -eq 1 ]",
            "echo a#b",
            "echo $#",
            "echo $# $#",
        ],
        &[],
    )
}

#[test]
fn shell_comment_after_a_control_operator_is_reported() -> Result<()> {
    check_each(
        "scripts/a.sh",
        &["true;#note", "true&&#note", "true||#note", "true|#note"],
        &[(1, "comment")],
    )
}

#[test]
fn shell_comment_at_line_start_or_after_whitespace_is_reported() -> Result<()> {
    check_each(
        "scripts/a.sh",
        &["# c", "  # c", "echo a # c", "echo a\t# c", "echo a   #c"],
        &[(1, "comment")],
    )
}

#[test]
fn quoted_hash_in_shell_is_not_a_comment() -> Result<()> {
    check_each(
        "scripts/a.sh",
        &[
            "echo \"# x\"",
            "echo '# x'",
            "printf '%s\\n' \"# shellcheck\"",
        ],
        &[],
    )
}

#[test]
fn shebang_on_line_one_of_a_hook_is_not_reported() -> Result<()> {
    check(".githooks/pre-commit", "#!/bin/sh\nset -eu\n", &[])
}

#[test]
fn shebang_on_line_one_of_a_script_is_reported() -> Result<()> {
    check("scripts/a.sh", "#!/bin/sh\nset -eu\n", &[(1, "comment")])
}

#[test]
fn shebang_on_a_later_line_of_a_hook_is_reported() -> Result<()> {
    check(
        ".githooks/pre-commit",
        "set -eu\n#!/bin/sh\n",
        &[(2, "comment")],
    )
}

#[test]
fn a_different_shebang_on_line_one_of_a_hook_is_reported() -> Result<()> {
    check(
        ".githooks/pre-commit",
        "#!/bin/bash\nset -eu\n",
        &[(1, "comment")],
    )
}

#[test]
fn every_file_under_githooks_is_scanned_as_shell() -> Result<()> {
    for path in [
        ".githooks/pre-commit",
        ".githooks/pre-push",
        ".githooks/commit-msg",
    ] {
        check(path, "true # c\n", &[(1, "comment")])?;
    }
    Ok(())
}

#[test]
fn shellcheck_directive_is_reported_once_as_its_own_kind() -> Result<()> {
    check_each(
        "scripts/a.sh",
        &[
            "# shellcheck disable=SC2086",
            "  #shellcheck source=pins.sh",
        ],
        &[(1, "shellcheck-directive")],
    )?;
    check(
        ".githooks/pre-commit",
        "# shellcheck disable=SC2086\n",
        &[(1, "shellcheck-directive")],
    )
}

#[test]
fn shellcheck_directive_after_code_is_reported() -> Result<()> {
    check(
        "scripts/a.sh",
        "x=1 # shellcheck disable=SC2034\n",
        &[(1, "shellcheck-directive")],
    )
}

#[test]
fn shellcheck_word_later_in_a_comment_is_a_plain_comment() -> Result<()> {
    check("scripts/a.sh", "# see shellcheck docs\n", &[(1, "comment")])
}

#[test]
fn toml_comment_attached_to_a_value_is_reported() -> Result<()> {
    check("a.toml", "x=1#note\n", &[(1, "comment")])
}

#[test]
fn toml_comments_after_a_value_and_on_their_own_line_are_reported() -> Result<()> {
    check("Cargo.toml", "key = 1 # c\n", &[(1, "comment")])?;
    check("Cargo.toml", "# c\n", &[(1, "comment")])
}

#[test]
fn every_listed_hash_file_type_reports_a_comment() -> Result<()> {
    for path in [
        "scripts/a.sh",
        ".githooks/pre-commit",
        "Cargo.toml",
        "crates/x/Cargo.toml",
        ".github/workflows/ci.yml",
        "a.yaml",
        "justfile",
        ".gitattributes",
        ".gitignore",
        ".config/pins.txt",
    ] {
        check(path, "# pinned 2026-12-01\n", &[(1, "comment")])?;
    }
    Ok(())
}

#[test]
fn codeowners_is_not_a_scanned_file_type() -> Result<()> {
    let source = text(&["# c", "/docs @o # c", "# shellcheck disable=SC2086"]);
    check(".github/CODEOWNERS", &source, &[])
}

#[test]
fn rust_string_over_several_lines_hides_a_path_pattern_before_an_inner_attribute() -> Result<()> {
    let source = text(&[
        "const HELP: &str = \"usage: tool [OPTIONS]",
        "    --glob PATTERN   files such as src/*.rs",
        "    --skip PATTERN   paths such as tests/**/*.rs",
        "\";",
        "#![allow(dead_code)]",
    ]);
    check_rust(&source, &[(5, "allow")])
}

#[test]
fn rust_string_over_several_lines_hides_comment_openers() -> Result<()> {
    let source = text(&["let s = \"a // b", "c /* d", "e\"; // real"]);
    check_rust(&source, &[(3, "comment")])
}

#[test]
fn rust_escaped_quote_does_not_end_a_string() -> Result<()> {
    let source = text(&[
        "let a = \"x \\\" // y\";",
        "let b = \"p \\\" /* q\";",
        "#[allow(x)]",
    ]);
    check_rust(&source, &[(3, "allow")])
}

#[test]
fn rust_string_ends_after_an_escaped_backslash() -> Result<()> {
    check_rust("let b = \"z\\\\\"; // real\n", &[(1, "comment")])
}

#[test]
fn rust_byte_string_follows_the_string_rules() -> Result<()> {
    let source = text(&["let a = b\"x // y\";", "let b = b\"q\\\" // r\"; // s"]);
    check_rust(&source, &[(2, "comment")])
}

#[test]
fn rust_c_string_follows_the_string_rules() -> Result<()> {
    let source = text(&["let a = c\"x /* y\";", "let b = c\"q\\\" // r\"; // s"]);
    check_rust(&source, &[(2, "comment")])
}

#[test]
fn rust_raw_string_backslash_is_an_ordinary_character() -> Result<()> {
    check_rust("let a = r\"\\\"; // c\n", &[(1, "comment")])
}

#[test]
fn rust_raw_string_with_one_hash_holds_quotes_and_comment_openers() -> Result<()> {
    let source = text(&["let a = r#\"say \"hi\" // x /* y\"#;", "#[allow(x)]"]);
    check_rust(&source, &[(2, "allow")])
}

#[test]
fn rust_raw_string_with_two_hashes_holds_a_quote_and_one_hash() -> Result<()> {
    let source = text(&["let a = r##\"a \"# // b\"##;", "#[allow(x)]"]);
    check_rust(&source, &[(2, "allow")])
}

#[test]
fn rust_raw_string_over_several_lines_hides_what_it_holds() -> Result<()> {
    let source = text(&[
        "let a = r#\"line one /*",
        "line two \"quoted\" //",
        "\"#; // after",
    ]);
    check_rust(&source, &[(3, "comment")])
}

#[test]
fn rust_raw_byte_and_raw_c_strings_follow_the_raw_rules() -> Result<()> {
    let source = text(&[
        "let a = br#\"a \" // b\"#;",
        "let b = cr\"x \\\"; // c",
        "let d = cr#\"a /* b\"#;",
        "#[allow(x)]",
    ]);
    check_rust(&source, &[(2, "comment"), (4, "allow")])
}

fn after_literal(literal: &str) -> String {
    text(&[literal, "let c = 1; // real", "#[allow(x)]"])
}

#[test]
fn rust_double_quote_character_literal_is_one_token() -> Result<()> {
    check_rust(
        &after_literal("let q = '\"';"),
        &[(2, "comment"), (3, "allow")],
    )
}

#[test]
fn rust_escaped_double_quote_character_literal_is_one_token() -> Result<()> {
    check_rust(
        &after_literal("let q = '\\\"';"),
        &[(2, "comment"), (3, "allow")],
    )
}

#[test]
fn rust_escaped_single_quote_character_literal_is_one_token() -> Result<()> {
    check_rust(
        &after_literal("let q = '\\'';"),
        &[(2, "comment"), (3, "allow")],
    )
}

#[test]
fn rust_byte_double_quote_literal_is_one_token() -> Result<()> {
    check_rust(
        &after_literal("let q = b'\"';"),
        &[(2, "comment"), (3, "allow")],
    )
}

#[test]
fn rust_lifetime_is_not_a_quote() -> Result<()> {
    let source = text(&[
        "fn f<'a>(x: &'a str) -> &'a str { x } // c",
        "static S: &'static str = \"\";",
        "#[allow(x)]",
    ]);
    check_rust(&source, &[(1, "comment"), (3, "allow")])
}

#[test]
fn rust_lifetime_next_to_a_character_literal_is_not_a_quote() -> Result<()> {
    let source = text(&["fn f<'a>(x: &'a str) { let c = 'x'; } // c", "#[allow(x)]"]);
    check_rust(&source, &[(1, "comment"), (2, "allow")])
}

#[test]
fn rust_comment_openers_inside_string_literals_start_nothing() -> Result<()> {
    let source = text(&[
        "let u = \"https://x\"; let v = \"/* y\"; let w = \"// z\";",
        "#[allow(x)]",
    ]);
    check_rust(&source, &[(2, "allow")])
}

#[test]
fn rust_attribute_after_a_string_on_the_same_line_is_reported() -> Result<()> {
    check_rust(
        "let s = \"x\"; #[allow(dead_code)] fn f() {}\n",
        &[(1, "allow")],
    )
}

#[test]
fn rust_attribute_after_a_raw_string_on_the_same_line_is_reported() -> Result<()> {
    check_rust(
        "const A: &str = r#\"x\"#; #[allow(dead_code)] fn f() {}\n",
        &[(1, "allow")],
    )
}

#[test]
fn rust_attribute_after_a_character_literal_on_the_same_line_is_reported() -> Result<()> {
    check_rust(
        "const A: char = '\"'; #[allow(dead_code)] fn f() {}\n",
        &[(1, "allow")],
    )
}

#[test]
fn rust_attribute_after_a_multi_line_string_is_reported_at_its_own_line() -> Result<()> {
    let source = text(&["let s = \"a", "b\"; #[allow(dead_code)] fn f() {}"]);
    check_rust(&source, &[(2, "allow")])
}

#[test]
fn rust_comment_right_after_a_string_ends_is_reported() -> Result<()> {
    check_rust("let s = \"a\";// c\n", &[(1, "comment")])
}

#[test]
fn rust_suppression_with_literal_arguments_is_found() -> Result<()> {
    check_rust(
        "#[cfg_attr(all(), doc = r\"\\\", allow(dead_code))]\n",
        &[(1, "allow")],
    )?;
    check_rust(
        "#[allow(dead_code, reason = \"a ) // b\")]\n",
        &[(1, "allow")],
    )?;
    check_rust(
        "#[allow(dead_code, reason = r#\"a \" /* b\"#)]\n",
        &[(1, "allow")],
    )
}

#[test]
fn rust_suppression_text_inside_a_literal_is_not_reported() -> Result<()> {
    check_each_rust(
        &[
            "let s = \"#[allow(x)]\";",
            "let s = r#\"#[expect(y)]\"#;",
            "let s = \"#[rustfmt::skip] #[mutants::skip] #[cfg(clippy)]\";",
            "let s = \"a\n#![allow(x)]\n\";",
        ],
        &[],
    )
}

#[test]
fn rust_quote_inside_a_comment_does_not_open_a_string() -> Result<()> {
    check_rust("// don't\n#[allow(x)]\n", &[(1, "comment"), (2, "allow")])?;
    check_rust("/* \" */ #[allow(x)]\n", &[(1, "comment"), (1, "allow")])
}

#[test]
fn rust_suppression_text_inside_a_comment_is_not_reported() -> Result<()> {
    check_rust("// #[allow(x)]\n", &[(1, "comment")])?;
    check_rust("/* #[expect(x)] */\n", &[(1, "comment")])
}

#[test]
fn rust_comment_opener_inside_a_comment_hides_nothing() -> Result<()> {
    check_rust("// /*\n#[allow(x)]\n", &[(1, "comment"), (2, "allow")])?;
    check_rust("/* // */ #[allow(x)]\n", &[(1, "comment"), (1, "allow")])
}

#[test]
fn rust_nested_block_comment_from_the_spec_is_one_comment_before_one_allow() -> Result<()> {
    check_rust(
        "/* a /* b */ \" */ #![allow(x)]\n",
        &[(1, "comment"), (1, "allow")],
    )?;
    check_rust(
        "/* a /* b */ \" */\n#![allow(x)]\n",
        &[(1, "comment"), (2, "allow")],
    )
}

#[test]
fn rust_block_comment_nested_two_levels_ends_at_its_outermost_close() -> Result<()> {
    check_rust(
        "/* 1 /* 2 /* 3 */ // */ \" */ #[allow(x)]\n",
        &[(1, "comment"), (1, "allow")],
    )?;
    check_rust("/* /* /* */ */ // */\n", &[(1, "comment")])
}

#[test]
fn rust_suppression_after_a_nested_block_comment_is_reported() -> Result<()> {
    check_rust(
        "/* /* a */ // */ #[expect(y)]\n",
        &[(1, "comment"), (1, "expect")],
    )
}

#[test]
fn rust_suppression_inside_a_nested_block_comment_is_not_reported() -> Result<()> {
    check_each_rust(
        &[
            "/* /* a */ #[allow(x)] */",
            "/* /* /* */ */ #[expect(y)] #[rustfmt::skip] #[mutants::skip] #[cfg(clippy)] */",
        ],
        &[(1, "comment")],
    )
}

#[test]
fn rust_quotes_inside_a_nested_block_comment_mean_nothing() -> Result<()> {
    check_rust(
        "/* /* \"*/\" */ #[allow(x)]\n",
        &[(1, "comment"), (1, "allow")],
    )?;
    check_rust("/* \"/*\" */ #[allow(x)] */\n", &[(1, "comment")])?;
    check_rust(
        "/* /* ' r#\" */ b\" */ #[allow(x)]\n",
        &[(1, "comment"), (1, "allow")],
    )
}

#[test]
fn rust_nested_block_comment_over_several_lines_counts_at_its_first_line_only() -> Result<()> {
    let source = text(&[
        "fn a() {}",
        "/* one",
        "/* two",
        "*/",
        "// still inside",
        "*/ fn b() {}",
        "// after",
    ]);
    check_any_added(&source, &[(2, "comment"), (7, "comment")])
}

#[test]
fn rust_block_comment_with_an_unclosed_inner_comment_runs_to_the_end_of_the_file() -> Result<()> {
    let source = text(&["/* a /* b */", "#[allow(x)]", "// c", "#![expect(y)]"]);
    check_any_added(&source, &[(1, "comment")])
}

#[test]
fn rust_comment_delimiters_in_strings_after_a_nested_block_comment_start_nothing() -> Result<()> {
    let source = text(&[
        "/* /* */ \" */ let a = \"/* x\";",
        "let b = \"*/ /*\"; // real",
        "#[allow(x)]",
    ]);
    check_rust(&source, &[(1, "comment"), (2, "comment"), (3, "allow")])
}

#[test]
fn shell_backslash_escapes_the_next_character_outside_single_quotes() -> Result<()> {
    check_each("scripts/a.sh", &["echo \\# x", "echo \"a\\\"# b\""], &[])?;
    check("scripts/a.sh", "echo a\\'b # c'd\n", &[(1, "comment")])
}

#[test]
fn shell_backslash_does_not_escape_inside_single_quotes() -> Result<()> {
    check("scripts/a.sh", "echo 'a\\' # c\n", &[(1, "comment")])
}

#[test]
fn shell_comment_on_the_here_document_opener_line_is_reported() -> Result<()> {
    let source = text(&["cat <<ZZ >f # note", "# body", "ZZ"]);
    check("scripts/a.sh", &source, &[(1, "comment"), (2, "comment")])
}

#[test]
fn shell_here_document_followed_by_a_redirection_scans_its_body() -> Result<()> {
    for opener in ["cat <<ZZ >file", "cat <<'ZZ' >file", "cat <<-ZZ | grep a"] {
        let source = text(&[opener, "# body", "ZZ", "# real"]);
        check("scripts/a.sh", &source, &[(2, "comment"), (4, "comment")])?;
    }
    Ok(())
}

#[test]
fn shell_here_document_without_a_later_marker_line_hides_nothing() -> Result<()> {
    check(
        "scripts/a.sh",
        &text(&["cat <<ZZ", "# body"]),
        &[(2, "comment")],
    )
}

#[test]
fn shell_quoted_here_document_marker_hides_nothing() -> Result<()> {
    for line in ["echo \"<<ZZ\"", "echo '<<ZZ'"] {
        let source = text(&[line, "# real", "ZZ"]);
        check("scripts/a.sh", &source, &[(2, "comment")])?;
    }
    Ok(())
}

#[test]
fn shell_here_document_marker_inside_a_comment_hides_nothing() -> Result<()> {
    let source = text(&["# <<ZZ", "# real"]);
    check("scripts/a.sh", &source, &[(1, "comment"), (2, "comment")])?;
    let trailing = text(&["echo x # <<ZZ", "# real"]);
    check("scripts/a.sh", &trailing, &[(1, "comment"), (2, "comment")])
}

#[test]
fn hook_files_follow_the_shell_quoting_rules() -> Result<()> {
    check(
        ".githooks/pre-commit",
        "echo 'a # b' # c\n",
        &[(1, "comment")],
    )?;
    check(
        ".githooks/pre-commit",
        "echo \"<<ZZ\"\n# real\n",
        &[(2, "comment")],
    )
}

#[test]
fn toml_backslash_does_not_escape_inside_single_quotes() -> Result<()> {
    check("a.toml", "name = 'a\\' # c\n", &[(1, "comment")])
}

#[test]
fn toml_comment_after_a_closed_string_is_reported() -> Result<()> {
    check("a.toml", "name = \"a\" # c\n", &[(1, "comment")])?;
    check("a.toml", "name = \"\" # c\n", &[(1, "comment")])?;
    check("a.toml", "name = \"a\"#c\n", &[(1, "comment")])
}

#[test]
fn yaml_apostrophe_inside_a_plain_value_is_not_a_quote() -> Result<()> {
    check("a.yml", "name: Owner's build # note\n", &[(1, "comment")])
}

#[test]
fn yaml_quote_in_the_middle_of_a_value_does_not_open_quoted_text() -> Result<()> {
    check("a.yml", "k: say \"x\" now # c\n", &[(1, "comment")])?;
    check("a.yml", "k: it's # c\n", &[(1, "comment")])
}

#[test]
fn yaml_comment_after_a_closed_quote_is_reported() -> Result<()> {
    check("a.yml", "name: \"a\" # note\n", &[(1, "comment")])
}

#[test]
fn lint_levels_reads_quoted_string_levels_of_the_workspace_tables() -> Result<()> {
    let manifest = text(&[
        "[workspace.lints.rust]",
        "unsafe_code = \"forbid\"",
        "",
        "[workspace.lints.clippy]",
        "unwrap_used = \"allow\"",
        "todo = \"deny\"",
        "dbg_macro = \"warn\"",
    ]);
    check_lint(
        &manifest,
        &[
            ("workspace.rust.unsafe_code", "forbid"),
            ("workspace.clippy.unwrap_used", "allow"),
            ("workspace.clippy.todo", "deny"),
            ("workspace.clippy.dbg_macro", "warn"),
        ],
    )
}

#[test]
fn lint_levels_reads_quoted_string_levels_of_the_member_tables() -> Result<()> {
    let manifest = text(&[
        "[package]",
        "name = \"m\"",
        "",
        "[lints.rust]",
        "unsafe_code = \"forbid\"",
        "",
        "[lints.clippy]",
        "todo = \"deny\"",
    ]);
    check_lint(
        &manifest,
        &[
            ("member.rust.unsafe_code", "forbid"),
            ("member.clippy.todo", "deny"),
        ],
    )
}

#[test]
fn lint_levels_reads_inline_table_levels() -> Result<()> {
    let manifest = text(&[
        "[workspace.lints.clippy]",
        "pedantic = { level = \"allow\", priority = -1 }",
        "",
        "[lints.clippy]",
        "nursery = { level = \"warn\" }",
    ]);
    check_lint(
        &manifest,
        &[
            ("workspace.clippy.pedantic", "allow"),
            ("member.clippy.nursery", "warn"),
        ],
    )
}

#[test]
fn lint_levels_reads_dotted_level_keys() -> Result<()> {
    let manifest = text(&[
        "[lints.clippy]",
        "expect_used.level = \"allow\"",
        "expect_used.priority = 1",
        "",
        "[workspace.lints.rust]",
        "unused.level = \"deny\"",
    ]);
    check_lint(
        &manifest,
        &[
            ("member.clippy.expect_used", "allow"),
            ("workspace.rust.unused", "deny"),
        ],
    )
}

#[test]
fn lint_levels_reads_nested_level_tables() -> Result<()> {
    let manifest = text(&[
        "[lints.clippy.panic]",
        "level = \"allow\"",
        "priority = 1",
        "",
        "[workspace.lints.clippy.todo]",
        "level = \"forbid\"",
    ]);
    check_lint(
        &manifest,
        &[
            ("member.clippy.panic", "allow"),
            ("workspace.clippy.todo", "forbid"),
        ],
    )
}

#[test]
fn lint_levels_reads_every_known_level_name() -> Result<()> {
    let manifest = text(&[
        "[lints.clippy]",
        "a = \"allow\"",
        "b = \"warn\"",
        "c = \"deny\"",
        "d = \"forbid\"",
    ]);
    check_lint(
        &manifest,
        &[
            ("member.clippy.a", "allow"),
            ("member.clippy.b", "warn"),
            ("member.clippy.c", "deny"),
            ("member.clippy.d", "forbid"),
        ],
    )
}

#[test]
fn lint_levels_ignores_the_workspace_flag_of_a_member() -> Result<()> {
    check_lint(
        "[package]\nname = \"m\"\n\n[lints]\nworkspace = true\n",
        &[],
    )
}

#[test]
fn lint_levels_of_a_manifest_without_lints_is_empty() -> Result<()> {
    check_lint("", &[])?;
    check_lint("[package]\nname = \"m\"\n", &[])?;
    check_lint("[workspace]\nmembers = []\n", &[])
}

#[test]
fn lint_levels_keeps_member_and_workspace_tables_apart() -> Result<()> {
    let manifest = text(&[
        "[workspace.lints.clippy]",
        "todo = \"deny\"",
        "",
        "[lints.clippy]",
        "todo = \"allow\"",
    ]);
    check_lint(
        &manifest,
        &[
            ("workspace.clippy.todo", "deny"),
            ("member.clippy.todo", "allow"),
        ],
    )
}

#[test]
fn lint_levels_rejects_an_array_level() {
    assert!(lint_levels("[lints.clippy]\nunwrap_used = [\"allow\"]\n").is_err());
}

#[test]
fn lint_levels_rejects_an_integer_level() {
    assert!(lint_levels("[lints.clippy]\nunwrap_used = 1\n").is_err());
}

#[test]
fn lint_levels_rejects_a_boolean_level() {
    assert!(lint_levels("[lints.clippy]\nunwrap_used = true\n").is_err());
}

#[test]
fn lint_levels_rejects_a_boolean_for_a_member_group() {
    assert!(lint_levels("[lints]\nrust = true\n").is_err());
    assert!(lint_levels("[lints]\nclippy = false\n").is_err());
}

#[test]
fn lint_levels_rejects_a_string_for_the_workspace_key() {
    assert!(lint_levels("[lints]\nworkspace = \"true\"\n").is_err());
    assert!(lint_levels("[lints]\nworkspace = \"deny\"\n").is_err());
}

#[test]
fn lint_levels_rejects_an_unknown_level_name() {
    assert!(lint_levels("[lints.clippy]\nunwrap_used = \"loud\"\n").is_err());
    assert!(lint_levels("[workspace.lints.rust]\nunused = { level = \"loud\" }\n").is_err());
}

#[test]
fn lint_levels_rejects_an_inline_table_without_a_level() {
    assert!(lint_levels("[lints.clippy]\npedantic = { priority = -1 }\n").is_err());
}

#[test]
fn lint_levels_rejects_a_nested_table_without_a_level() {
    assert!(lint_levels("[lints.clippy.panic]\npriority = 1\n").is_err());
}

#[test]
fn lint_levels_rejects_a_level_key_that_is_not_a_string() {
    assert!(lint_levels("[lints.clippy]\npedantic = { level = 1 }\n").is_err());
    assert!(lint_levels("[lints.clippy]\npanic.level = [\"allow\"]\n").is_err());
}

#[test]
fn lint_levels_rejects_text_that_is_not_toml() {
    assert!(lint_levels("[lints.clippy\nx = \n").is_err());
}

#[derive(Debug)]
struct Occurrence {
    kind: &'static str,
    first: usize,
}

fn start_line(tree: &TokenTree) -> usize {
    tree.span().start().line
}

fn is_punct(tree: Option<&TokenTree>, wanted: char) -> bool {
    matches!(tree, Some(TokenTree::Punct(punct)) if punct.as_char() == wanted)
}

fn is_ident(tree: Option<&TokenTree>, wanted: &str) -> bool {
    matches!(tree, Some(TokenTree::Ident(ident)) if ident.to_string().trim_start_matches("r#") == wanted)
}

fn before(trees: &[TokenTree], index: usize) -> Option<&TokenTree> {
    index
        .checked_sub(1)
        .and_then(|previous| trees.get(previous))
}

fn call_occurrence(trees: &[TokenTree], index: usize, kind: &'static str) -> Option<Occurrence> {
    let open = trees.get(index + 1)?;
    let is_call =
        matches!(open, TokenTree::Group(group) if group.delimiter() == Delimiter::Parenthesis);
    let member = is_punct(before(trees, index), '.') || is_punct(before(trees, index), ':');
    let word = trees.get(index)?;
    (is_call && !member).then(|| Occurrence {
        kind,
        first: start_line(word),
    })
}

fn path_occurrence(trees: &[TokenTree], index: usize, kind: &'static str) -> Option<Occurrence> {
    let separated = is_punct(trees.get(index + 1), ':') && is_punct(trees.get(index + 2), ':');
    let word = trees.get(index)?;
    let tail = trees.get(index + 3)?;
    (separated && is_ident(Some(tail), "skip")).then(|| Occurrence {
        kind,
        first: start_line(word),
    })
}

fn lint_name_in_a_list(trees: &[TokenTree], index: usize, delimiter: Delimiter) -> bool {
    let path = is_punct(trees.get(index + 1), ':') && is_punct(trees.get(index + 2), ':');
    let name = matches!(trees.get(index + 3), Some(TokenTree::Ident(_)));
    let ends = trees
        .get(index + 4)
        .map_or(delimiter == Delimiter::Parenthesis, |next| {
            is_punct(Some(next), ',')
        });
    path && name && ends
}

fn word_occurrence(trees: &[TokenTree], index: usize, delimiter: Delimiter) -> Option<Occurrence> {
    let word = trees.get(index)?;
    let name = match word {
        TokenTree::Ident(ident) => ident.to_string(),
        TokenTree::Group(_) | TokenTree::Punct(_) | TokenTree::Literal(_) => return None,
    };
    let alone = |kind| {
        Some(Occurrence {
            kind,
            first: start_line(word),
        })
    };
    match name.trim_start_matches("r#") {
        "allow" | "warn" => call_occurrence(trees, index, "allow"),
        "expect" => call_occurrence(trees, index, "expect"),
        "automatically_derived" => alone("allow"),
        "rustfmt_skip" => alone("rustfmt-skip"),
        "rustfmt" => path_occurrence(trees, index, "rustfmt-skip"),
        "mutants" => path_occurrence(trees, index, "mutants-skip"),
        "clippy" if !lint_name_in_a_list(trees, index, delimiter) => alone("cfg-clippy"),
        _ => None,
    }
}

fn find_words(trees: &[TokenTree], delimiter: Delimiter, found: &mut Vec<Occurrence>) {
    for (index, tree) in trees.iter().enumerate() {
        found.extend(word_occurrence(trees, index, delimiter));
        if let TokenTree::Group(group) = tree {
            let inner: Vec<TokenTree> = group.stream().into_iter().collect();
            find_words(&inner, group.delimiter(), found);
        }
    }
}

fn token_occurrences(source: &str) -> Result<Vec<Occurrence>> {
    let stream = TokenStream::from_str(source)?;
    let trees: Vec<TokenTree> = stream.into_iter().collect();
    let mut found = Vec::new();
    find_words(&trees, Delimiter::None, &mut found);
    Ok(found)
}

fn expected_suppressions(source: &str) -> Result<Hits> {
    let mut want: Hits = token_occurrences(source)?
        .into_iter()
        .map(|found| (found.first, found.kind))
        .collect();
    want.sort_unstable();
    Ok(want)
}

fn actual_suppressions(source: &str, added: &BTreeSet<usize>) -> Result<Hits> {
    let mut got = scan("src/a.rs", source, added)?;
    got.retain(|hit| hit.1 != "comment");
    Ok(got)
}

fn fail(error: impl std::fmt::Display) -> TestCaseError {
    TestCaseError::fail(error.to_string())
}

const PLAIN_PIECES: &[&str] = &[
    "a",
    " ",
    "//",
    "/*",
    "*/",
    "#[allow(x)]",
    "'",
    "\n",
    "\\\"",
    "\\\\",
    "allow(",
    "#![expect(y)]",
    "https://x",
    "src/*.rs",
];

const RAW_PIECES: &[&str] = &[
    "a",
    " ",
    "//",
    "/*",
    "*/",
    "#[allow(x)]",
    "'",
    "\n",
    "\\",
    "allow(",
    "src/*.rs",
];

const RAW_QUOTED: &[&str] = &["a \"q\" b", " \"x /* y\" "];

const RAW_HASHED: &[&str] = &[" \"# x "];

const CHARS: &[&str] = &[
    "'a'", "'\"'", "'\\\"'", "'\\''", "b'\"'", "'\\\\'", "'/'", "'*'", "'#'", "'é'", "'…'",
];

const LIFETIMES: &[&str] = &[
    "fn f<'a>(x: &'a str) -> &'a str { x }",
    "static S: &'static str = \"s\";",
    "impl<'a, 'b: 'a> T for U<'a, 'b> {}",
];

const COMMENT_PIECES: &[&str] = &[
    "note",
    " ",
    "\"",
    "'",
    "#[allow(x)]",
    "//",
    "it's",
    "src/*.rs",
    "https://x",
];

const BLOCK_PIECES: &[&str] = &[
    "note",
    " ",
    "\"",
    "'",
    "#[allow(x)]",
    "//",
    "it's",
    "r#\"",
    " * / ",
    " / * ",
    " ** ",
    "expect(y)",
    "rustfmt::skip",
    "mutants::skip",
    "cfg(clippy)",
];

const NESTED_EDGES: &[&str] = &[
    " /**/ ",
    " /*/ x */ ",
    " /* x **/ ",
    " \"/*\" */ ",
    " /* \"*/\" ",
    " '/*' */ ",
    " /* // */ ",
];

fn joined(set: Vec<&'static str>, most: usize) -> BoxedStrategy<String> {
    prop::collection::vec(prop::sample::select(set), 0..most)
        .prop_map(|parts| parts.concat())
        .boxed()
}

fn plain_string() -> BoxedStrategy<String> {
    let prefix = prop::sample::select(vec!["", "b", "c"]);
    (prefix, joined(PLAIN_PIECES.to_vec(), 6))
        .prop_map(|(prefix, body)| format!("{prefix}\"{body}\""))
        .boxed()
}

fn raw_string() -> BoxedStrategy<String> {
    let prefix = prop::sample::select(vec!["r", "br", "cr"]);
    let hashes = 0usize..3;
    (prefix, hashes)
        .prop_flat_map(|(prefix, count)| {
            let mut set = RAW_PIECES.to_vec();
            if count >= 1 {
                set.extend_from_slice(RAW_QUOTED);
            }
            if count == 2 {
                set.extend_from_slice(RAW_HASHED);
            }
            joined(set, 6).prop_map(move |body| {
                let marks = "#".repeat(count);
                format!("{prefix}{marks}\"{body}\"{marks}")
            })
        })
        .boxed()
}

fn character() -> BoxedStrategy<String> {
    prop::sample::select(CHARS.to_vec())
        .prop_map(str::to_string)
        .boxed()
}

fn literal() -> BoxedStrategy<String> {
    prop_oneof![
        3 => plain_string(),
        3 => raw_string(),
        2 => character(),
    ]
    .boxed()
}

fn line_comment() -> BoxedStrategy<String> {
    let lead = prop::sample::select(vec!["// ", "//", "/// ", "//! "]);
    (lead, joined(COMMENT_PIECES.to_vec(), 5))
        .prop_map(|(lead, body)| format!("{lead}{body}"))
        .boxed()
}

fn block_word() -> BoxedStrategy<String> {
    prop::sample::select(BLOCK_PIECES.to_vec())
        .prop_map(str::to_string)
        .boxed()
}

fn nested_around(piece: BoxedStrategy<String>) -> BoxedStrategy<String> {
    prop::collection::vec(piece, 0..4)
        .prop_map(|parts| format!("/* {} */", parts.concat()))
        .boxed()
}

fn block_piece() -> BoxedStrategy<String> {
    let inner = prop_oneof![
        3 => block_word(),
        1 => nested_around(block_word()),
    ]
    .boxed();
    prop_oneof![
        12 => block_word(),
        1 => nested_around(inner),
        1 => prop::sample::select(NESTED_EDGES.to_vec()).prop_map(str::to_string),
    ]
    .boxed()
}

fn block_body() -> BoxedStrategy<String> {
    prop::collection::vec(block_piece(), 0..5)
        .prop_map(|parts| parts.concat())
        .boxed()
}

fn block_comment() -> BoxedStrategy<String> {
    block_body()
        .prop_map(|body| format!("/* {body} */"))
        .boxed()
}

fn block_comment_over_lines() -> BoxedStrategy<String> {
    (block_body(), block_body())
        .prop_map(|(first, second)| format!("/* {first}\n{second} */"))
        .boxed()
}

const SEPARATORS: &[&str] = &[
    " ",
    "",
    "\n",
    "\n    ",
    " /* c */ ",
    " // c\n",
    "/*c\nd*/",
    " /* c /* d */ \" */ ",
    "/*c /* d\n*/ ' e*/",
];

const ARGUMENTS: &[&str] = &[
    "x",
    "dead_code",
    "clippy::x",
    "clippy :: x",
    "unused, dead_code",
    "reason = \"why\"",
    "reason = \"a ) // b\"",
    "reason = r\"\\\"",
    "reason = r#\"a \"b\" /* c\"#",
    "Policy::allow(x)",
    "perms.expect(y)",
    "doc = '\"'",
    "x = \"allow(y)\"",
    "f(g(h))",
    "f(\n    g\n)",
];

fn separator() -> impl Strategy<Value = &'static str> {
    prop::sample::select(SEPARATORS.to_vec())
}

fn argument() -> impl Strategy<Value = &'static str> {
    prop::sample::select(ARGUMENTS.to_vec())
}

fn wrapped(core: &str, wrap: usize, bang: bool, lead: &str) -> String {
    let body = match wrap {
        0 => core.to_string(),
        1 => format!("cfg_attr(test, {core})"),
        _ => format!("cfg_attr(a, cfg_attr(b, {core}))"),
    };
    let mark = if bang { "!" } else { "" };
    format!("#{mark}[{lead}{body}]")
}

fn call_attribute() -> BoxedStrategy<String> {
    let word = prop::sample::select(vec!["allow", "expect", "warn", "deny"]);
    let seps = (separator(), separator(), separator(), separator());
    let args = (argument(), argument());
    (word, seps, args, 0usize..3, any::<bool>(), separator())
        .prop_map(|(word, (s1, s2, s3, s4), (a1, a2), wrap, bang, lead)| {
            let core = format!("{word}{s1}({s2}{a1},{s3}{a2}{s4})");
            wrapped(&core, wrap, bang, lead)
        })
        .boxed()
}

fn path_attribute() -> BoxedStrategy<String> {
    let word = prop::sample::select(vec!["rustfmt", "mutants"]);
    (
        word,
        separator(),
        separator(),
        0usize..3,
        any::<bool>(),
        separator(),
    )
        .prop_map(|(word, s1, s2, wrap, bang, lead)| {
            wrapped(&format!("{word}{s1}::{s2}skip"), wrap, bang, lead)
        })
        .boxed()
}

fn fixed_attribute() -> BoxedStrategy<String> {
    let core = prop::sample::select(vec![
        "rustfmt_skip",
        "automatically_derived",
        "mutants::r#skip",
        "clippy::msrv = \"1.0.0\"",
        "rustfmt::skip::macros(vec)",
        "doc = \"x\"",
        "test",
        "derive(Debug)",
    ]);
    (core, 0usize..3, any::<bool>(), separator())
        .prop_map(|(core, wrap, bang, lead)| wrapped(core, wrap, bang, lead))
        .boxed()
}

const CLIPPY_ATTRIBUTES: &[&str] = &[
    "#[cfg(not(clippy))]",
    "#[cfg(clippy)]",
    "#![cfg_attr(clippy, allow(x))]",
    "#[cfg_attr(clippy, expect(x))]",
    "#[cfg_attr(clippy, rustfmt::skip)]",
    "#[cfg(all(test, clippy))]",
    "#[cfg_attr(test, allow(clippy::x))]",
    "#[cfg_attr(test, expect(clippy :: x))]",
    "#[cfg(test)]",
    "#[allow(clippy::x)]",
    "#[cfg_attr(test, allow(clippy))]",
    "#[cfg(any(windows, clippy))]",
    "#[cfg(any(clippy, not(clippy)))]",
    "#[deny(clippy::x, clippy::y)]",
    "#[clippy::msrv = \"1.0.0\"]",
];

fn clippy_attribute() -> BoxedStrategy<String> {
    let gap = prop_oneof![
        3 => Just(" "),
        2 => Just(" /* c */ "),
        1 => Just(" /* c /* d */ \" */ "),
    ];
    (prop::sample::select(CLIPPY_ATTRIBUTES.to_vec()), gap)
        .prop_map(|(attribute, gap)| attribute.replace(' ', gap))
        .boxed()
}

fn cfg_attribute() -> BoxedStrategy<String> {
    let head = prop::sample::select(vec![
        ("cfg", "clippy"),
        ("cfg", "not(clippy)"),
        ("cfg", "all(test, clippy)"),
        ("cfg_attr", "clippy, allow(x)"),
        ("cfg_attr", "test, expect(clippy)"),
        ("cfg_attr", "test, allow(clippy::x)"),
    ]);
    (head, separator(), separator(), separator(), any::<bool>())
        .prop_map(|((word, inner), s1, s2, s3, bang)| {
            let mark = if bang { "!" } else { "" };
            format!("#{mark}[{word}{s1}({s2}{inner}{s3})]")
        })
        .boxed()
}

fn attribute_prefix() -> BoxedStrategy<String> {
    prop_oneof![
        4 => Just(String::new()),
        2 => literal().prop_map(|lit| format!("let _ = {lit}; ")),
        1 => block_comment().prop_map(|comment| format!("{comment} ")),
        1 => block_comment_over_lines().prop_map(|comment| format!("{comment} ")),
    ]
    .boxed()
}

fn attribute_fragment() -> BoxedStrategy<String> {
    let attribute = prop_oneof![
        4 => call_attribute(),
        2 => path_attribute(),
        1 => fixed_attribute(),
        3 => clippy_attribute(),
        3 => cfg_attribute(),
    ];
    let suffix = prop::sample::select(vec!["", " fn f() {}"]);
    (attribute_prefix(), attribute, suffix)
        .prop_map(|(prefix, attribute, suffix)| format!("{prefix}{attribute}{suffix}\n"))
        .boxed()
}

const CODE_LINES: &[&str] = &[
    "fn f() {}",
    "x.allow(y);",
    "p.expect(\"m\");",
    "Policy::allow(x);",
    "skip_whitespace();",
    "let n = 1;",
    "perms.allow (x);",
    "Option::expect(v, \"m\");",
    "",
    "allow(x);",
    "log.warn(x);",
    "log::warn(x);",
    "warn!(x);",
    "warn (x);",
    "f(a: allow(x));",
    "m!(not(clippy));",
    "use clippy::x;",
    "f(clippy::x);",
    "f(clippy::x::y);",
    "m![clippy::x];",
    "m![clippy::x, clippy::y];",
    "m! { clippy }",
    "use mutants::skip;",
];

fn filler_fragment() -> BoxedStrategy<String> {
    prop_oneof![
        3 => prop::sample::select(CODE_LINES.to_vec()).prop_map(|line| format!("{line}\n")),
        2 => literal().prop_map(|lit| format!("let _ = {lit};\n")),
        1 => prop::sample::select(LIFETIMES.to_vec()).prop_map(|line| format!("{line}\n")),
        1 => line_comment().prop_map(|comment| format!("{comment}\n")),
        1 => block_comment().prop_map(|comment| format!("{comment}\n")),
        1 => block_comment_over_lines().prop_map(|comment| format!("{comment}\n")),
    ]
    .boxed()
}

fn rust_source() -> BoxedStrategy<String> {
    let fragment = prop_oneof![
        3 => attribute_fragment(),
        2 => filler_fragment(),
    ];
    prop::collection::vec(fragment, 1..8)
        .prop_map(|parts| parts.concat())
        .boxed()
}

fn added_lines() -> impl Strategy<Value = BTreeSet<usize>> {
    prop::collection::btree_set(1usize..40, 0..10)
}

fn compare_suppressions(source: &str, added: &BTreeSet<usize>) -> Case {
    let want = expected_suppressions(source).map_err(fail)?;
    let got = actual_suppressions(source, added).map_err(fail)?;
    prop_assert_eq!(got, want, "source: {:?} added: {:?}", source, added);
    Ok(())
}

proptest! {
    #![proptest_config(config(11, 300))]

    #[test]
    fn random_rust_suppressions_match_the_token_stream_when_every_line_is_added(source in rust_source()) {
        let added: BTreeSet<usize> = (1..=source.split('\n').count()).collect();
        compare_suppressions(&source, &added)?;
    }

    #[test]
    fn random_rust_suppressions_match_the_token_stream_for_random_added_lines(
        source in rust_source(),
        added in added_lines(),
    ) {
        compare_suppressions(&source, &added)?;
    }
}

const SELECT_CONDITIONS: &[&str] = &[
    "_",
    "unix",
    "clippy",
    "not(clippy)",
    "any(test, clippy)",
    "feature = \"clippy\"",
];

const SELECT_BODIES: &[&str] = &["{}", "{ clippy::f(); }", "{ f(\"clippy\"); }", "{ g(); }"];

const SELECT_GROUPS: &[(&str, &str)] = &[("{", "}"), ("(", ");"), ("[", "];")];

fn select_fragment() -> BoxedStrategy<String> {
    let arm = (
        prop::sample::select(SELECT_CONDITIONS.to_vec()),
        separator(),
        prop::sample::select(SELECT_BODIES.to_vec()),
    )
        .prop_map(|(condition, gap, body)| format!("{condition} =>{gap}{body}\n"));
    (
        prop::sample::select(vec!["cfg_select", "my_select"]),
        separator(),
        separator(),
        prop::sample::select(SELECT_GROUPS.to_vec()),
        prop::collection::vec(arm, 0..4),
    )
        .prop_map(|(name, first, second, (open, close), arms)| {
            let arms = arms.concat();
            format!("{name}{first}!{second}{open}{arms}{close}\n")
        })
        .boxed()
}

fn select_source() -> BoxedStrategy<String> {
    let fragment = prop_oneof![
        3 => select_fragment(),
        1 => attribute_fragment(),
        1 => filler_fragment(),
    ];
    prop::collection::vec(fragment, 1..6)
        .prop_map(|parts| parts.concat())
        .boxed()
}

proptest! {
    #![proptest_config(config(17, 300))]

    #[test]
    fn random_cfg_select_calls_match_the_token_stream(
        source in select_source(),
        added in added_lines(),
    ) {
        compare_suppressions(&source, &added)?;
    }
}

struct Built {
    source: String,
    comments: Vec<usize>,
}

#[derive(Clone, Debug)]
enum Tail {
    Nothing,
    Line(String),
    Attached(String),
    Inline(String),
    Over(String),
    Safety,
    BlankSafety,
    External,
}

fn tail() -> BoxedStrategy<Tail> {
    prop_oneof![
        2 => Just(Tail::Nothing),
        3 => line_comment().prop_map(Tail::Line),
        2 => line_comment().prop_map(Tail::Attached),
        2 => block_comment().prop_map(Tail::Inline),
        1 => block_comment_over_lines().prop_map(Tail::Over),
        1 => Just(Tail::Safety),
        1 => Just(Tail::BlankSafety),
        1 => Just(Tail::External),
    ]
    .boxed()
}

fn comment_prefix() -> BoxedStrategy<String> {
    prop_oneof![
        3 => Just(String::new()),
        2 => Just("x();".to_string()),
        3 => literal().prop_map(|lit| format!("let _ = {lit};")),
        1 => prop::sample::select(LIFETIMES.to_vec()).prop_map(str::to_string),
    ]
    .boxed()
}

fn counted(tail: &Tail) -> bool {
    match tail {
        Tail::Nothing | Tail::Safety | Tail::External => false,
        Tail::Line(_) | Tail::Attached(_) | Tail::Inline(_) | Tail::Over(_) | Tail::BlankSafety => {
            true
        }
    }
}

fn tail_text(tail: &Tail) -> String {
    match tail {
        Tail::Nothing => String::new(),
        Tail::Line(comment) | Tail::Inline(comment) | Tail::Over(comment) => comment.clone(),
        Tail::Attached(comment) => comment.trim_end().to_string(),
        Tail::Safety => "// SAFETY: why".to_string(),
        Tail::BlankSafety => "// SAFETY:".to_string(),
        Tail::External => "// EXTERNAL: https://x y".to_string(),
    }
}

fn build_comments(parts: &[(String, Tail)]) -> Built {
    let mut source = String::new();
    let mut comments = Vec::new();
    for (prefix, tail) in parts {
        let line = source.matches('\n').count() + 1 + prefix.matches('\n').count();
        let joiner = match tail {
            Tail::Attached(_) | Tail::Nothing => "",
            Tail::Line(_)
            | Tail::Inline(_)
            | Tail::Over(_)
            | Tail::Safety
            | Tail::BlankSafety
            | Tail::External => {
                if prefix.is_empty() {
                    ""
                } else {
                    " "
                }
            }
        };
        if counted(tail) {
            comments.push(line);
        }
        source.extend([prefix.as_str(), joiner, tail_text(tail).as_str(), "\n"]);
    }
    Built { source, comments }
}

fn comment_parts() -> impl Strategy<Value = Vec<(String, Tail)>> {
    prop::collection::vec((comment_prefix(), tail()), 1..8)
}

fn compare_comments(parts: &[(String, Tail)], subset: Option<&BTreeSet<usize>>) -> Case {
    let built = build_comments(parts);
    let added: BTreeSet<usize> = subset
        .cloned()
        .unwrap_or_else(|| (1..=built.source.split('\n').count()).collect());
    let want: Hits = built
        .comments
        .iter()
        .map(|line| (*line, "comment"))
        .collect();
    let got = scan("src/a.rs", &built.source, &added).map_err(fail)?;
    prop_assert_eq!(got, want, "source: {:?} added: {:?}", built.source, added);
    Ok(())
}

proptest! {
    #![proptest_config(config(12, 300))]

    #[test]
    fn random_rust_comments_match_the_generated_lines_when_every_line_is_added(parts in comment_parts()) {
        compare_comments(&parts, None)?;
    }

    #[test]
    fn random_rust_comments_match_the_generated_lines_for_random_added_lines(
        parts in comment_parts(),
        added in added_lines(),
    ) {
        compare_comments(&parts, Some(&added))?;
    }
}

fn shell_marks(line: &str) -> Vec<&'static str> {
    let kinds: BTreeSet<&'static str> = line
        .match_indices('#')
        .filter_map(|(index, _)| {
            let (before, rest) = line.split_at(index);
            let inside_a_word = before
                .chars()
                .next_back()
                .is_some_and(|last| last.is_ascii_graphic() && !";|&()<>`".contains(last));
            let after = rest.trim_start_matches('#');
            let word = after.trim_start_matches(|mark: char| !mark.is_ascii_graphic());
            if inside_a_word {
                None
            } else if rest.len() - after.len() == 1 && word.starts_with("shellcheck") {
                Some("shellcheck-directive")
            } else if rest.starts_with("# EXTERNAL: https://") {
                None
            } else {
                Some("comment")
            }
        })
        .collect();
    kinds.into_iter().collect()
}

const SHELL_WORDS: &[&str] = &[
    "echo",
    "a",
    "a#b",
    "$#",
    "${#list}",
    "\"x # y\"",
    "'p # q'",
    "\"it's\"",
    "'say \"hi\"'",
    "\\#",
    "\"a\\\"# b\"",
    "'a\\'",
    "x=1",
    "[",
    "-eq",
    ";",
];

const SHELL_ENDINGS: &[&str] = &[
    "",
    "# note",
    "#note",
    ";#note",
    "&&#note",
    "||#note",
    "|#note",
    "; # note",
    ";",
    "(#note",
    ")#note",
    "<#note",
    ">#note",
    "`#note",
    "=#note",
    "# EXTERNAL: https://example.com/x",
    "\u{e9}#note",
    "\u{feff}#note",
    "# shellcheck disable=SC2086",
    "\u{200b}#\u{200b}shellcheck disable=SC2086",
    "a#shellcheck",
    "## shellcheck",
    "# note # shellcheck disable=SC2086",
];

fn shell_line() -> BoxedStrategy<String> {
    let words = prop::collection::vec(prop::sample::select(SHELL_WORDS.to_vec()), 0..6);
    let sep = prop::sample::select(vec![" ", "  ", "\t"]);
    (words, sep, prop::sample::select(SHELL_ENDINGS.to_vec()))
        .prop_map(|(words, sep, ending)| {
            let mut parts: Vec<&str> = words;
            if !ending.is_empty() {
                parts.push(ending);
            }
            parts.join(sep)
        })
        .boxed()
}

fn compare_lines(
    path: &str,
    lines: &[String],
    marks: fn(&str) -> Vec<&'static str>,
    subset: &BTreeSet<usize>,
) -> Case {
    let source = format!("{}\n", lines.join("\n"));
    let mut want = Hits::new();
    let mut older = None;
    for (index, line) in lines.iter().enumerate() {
        for kind in marks(line) {
            let hit = (index + 1, kind);
            if kind != "comment" || subset.contains(&hit.0) {
                want.push(hit);
            } else {
                older = older.or(Some(hit));
            }
        }
    }
    want.extend(older);
    want.sort_unstable();
    let got = scan(path, &source, subset).map_err(fail)?;
    prop_assert_eq!(got, want, "source: {:?} added: {:?}", source, subset);
    Ok(())
}

fn lines_added(count: usize, mask: &[bool]) -> BTreeSet<usize> {
    (1..=count)
        .filter(|line| mask.get(line - 1).copied().unwrap_or(true))
        .collect()
}

fn masked_lines(line: BoxedStrategy<String>) -> impl Strategy<Value = (Vec<String>, Vec<bool>)> {
    (
        prop::collection::vec(line, 1..8),
        prop::collection::vec(any::<bool>(), 8),
    )
}

proptest! {
    #![proptest_config(config(13, 300))]

    #[test]
    fn random_shell_lines_match_the_comment_reference((lines, mask) in masked_lines(shell_line())) {
        let added = lines_added(lines.len(), &mask);
        compare_lines("scripts/a.sh", &lines, shell_marks, &added)?;
    }
}

const OPENERS: &[&str] = &[
    "cat <<ZZ",
    "cat << ZZ",
    "cat <<'ZZ'",
    "cat <<\"ZZ\"",
    "cat <<-ZZ",
];

const OPENER_ENDINGS: &[&str] = &["", " | grep a", " > f", " >f", " 2>&1"];

const QUOTED_MARKERS: &[&str] = &[
    "echo \"<<ZZ\"",
    "echo '<<ZZ'",
    "echo x # <<ZZ",
    "echo \"a\" '<<ZZ' # note",
    "echo \"<<ZZ\" # note",
];

fn body_line() -> BoxedStrategy<String> {
    prop_oneof![
        3 => shell_line(),
        1 => Just("don't".to_string()),
        1 => Just("\"unterminated".to_string()),
        1 => Just("# comment".to_string()),
    ]
    .boxed()
}

fn block() -> BoxedStrategy<Vec<String>> {
    prop_oneof![
        3 => shell_line().prop_map(|line| vec![line]),
        4 => (
            prop::sample::select(OPENERS.to_vec()),
            prop::sample::select(OPENER_ENDINGS.to_vec()),
            prop::collection::vec(body_line(), 0..4),
        )
            .prop_map(|(opener, ending, mut lines)| {
                lines.insert(0, format!("{opener}{ending}"));
                lines.push("ZZ".to_string());
                lines
            }),
        2 => prop::sample::select(QUOTED_MARKERS.to_vec()).prop_map(|line| vec![line.to_string()]),
    ]
    .boxed()
}

proptest! {
    #![proptest_config(config(14, 300))]

    #[test]
    fn random_shell_texts_with_real_and_quoted_here_documents_match_the_reference(
        blocks in prop::collection::vec(block(), 1..6),
        mask in prop::collection::vec(any::<bool>(), 32),
    ) {
        let lines = blocks.concat();
        let added = lines_added(lines.len(), &mask);
        compare_lines("scripts/a.sh", &lines, shell_marks, &added)?;
    }
}

fn text_marks(line: &str) -> Vec<&'static str> {
    line.match_indices('#')
        .any(|(index, _)| {
            line.get(index..)
                .is_some_and(|rest| !rest.starts_with("# EXTERNAL: https://"))
        })
        .then_some("comment")
        .into_iter()
        .collect()
}

const TOML_ATOMS: &[&str] = &[
    "a",
    "1",
    "=",
    "\"s # t\"",
    "'s # t'",
    "\"a\\\"#b\"",
    "'a\\'",
    "\"a\\\\\"",
    "[t]",
    "x=1",
    "\"\"",
    "[a.\"b#c\"]",
];

const TOML_ENDINGS: &[&str] = &[
    "",
    " # note",
    "#note",
    " #note",
    "  # note",
    " # EXTERNAL: https://example.com/x",
];

fn toml_line() -> BoxedStrategy<String> {
    let atoms = prop::collection::vec(prop::sample::select(TOML_ATOMS.to_vec()), 0..6);
    (atoms, prop::sample::select(TOML_ENDINGS.to_vec()))
        .prop_map(|(atoms, ending)| format!("{}{ending}", atoms.join(" ")))
        .boxed()
}

proptest! {
    #![proptest_config(config(15, 300))]

    #[test]
    fn random_toml_lines_match_the_comment_reference((lines, mask) in masked_lines(toml_line())) {
        let added = lines_added(lines.len(), &mask);
        compare_lines("a.toml", &lines, text_marks, &added)?;
    }
}

const YAML_PREFIXES: &[&str] = &[
    "", "  ", "- ", "  - ", "key: ", "- key: ", "[", "{k: ", "key: [", "[a, ", "key:",
];

const YAML_VALUES: &[&str] = &[
    "plain",
    "Owner's build",
    "it's",
    "a#b",
    "say \"x\" now",
    "\"q # r\"",
    "'q # r'",
    "'it''s # b'",
    "\"\"",
    "''",
];

const YAML_TAILS: &[&str] = &["", "]", "}", ", 'b # c'", ", plain", ", \"d # e\"]"];

const YAML_ENDINGS: &[&str] = &[
    "",
    " # note",
    "  # note",
    " #note",
    "#note",
    " # EXTERNAL: https://example.com/x",
];

fn yaml_line() -> BoxedStrategy<String> {
    (
        prop::sample::select(YAML_PREFIXES.to_vec()),
        prop::sample::select(YAML_VALUES.to_vec()),
        prop::sample::select(YAML_TAILS.to_vec()),
        prop::sample::select(YAML_ENDINGS.to_vec()),
    )
        .prop_map(|(prefix, value, tail, ending)| format!("{prefix}{value}{tail}{ending}"))
        .boxed()
}

proptest! {
    #![proptest_config(config(16, 300))]

    #[test]
    fn random_yaml_lines_match_the_comment_reference((lines, mask) in masked_lines(yaml_line())) {
        let added = lines_added(lines.len(), &mask);
        compare_lines("ci.yml", &lines, text_marks, &added)?;
    }
}
