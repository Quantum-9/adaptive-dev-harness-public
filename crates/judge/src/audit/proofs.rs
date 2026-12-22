#![cfg(kani)]

use super::{BTreeSet, Declaration, Review};

#[kani::proof]
#[kani::unwind(8)]
fn audit_one_declaration_per_finding() {
    let adrs = BTreeSet::new();
    let [same_first_path, same_second_kind, report_at_a] = kani::any::<[bool; 3]>();
    let mut review = Review {
        declarations: vec![
            Declaration {
                kind: "comment",
                path: if same_first_path { "a" } else { "b" },
                reason: "first",
            },
            Declaration {
                kind: if same_second_kind { "comment" } else { "allow" },
                path: "a",
                reason: "second",
            },
        ],
        adrs: &adrs,
        findings: Vec::new(),
    };
    let path = if report_at_a { "a" } else { "c" };
    let first_matches = report_at_a && same_first_path;
    let second_matches = report_at_a && same_second_kind;
    let matching = usize::from(first_matches) + usize::from(second_matches);
    review.report(path, 1, "comment");
    assert!(
        review.findings.len() == 1
            && review.findings.last().map(|finding| finding.declared) == Some(matching > 0),
        "proof: report adds one finding and declares it when a matching declaration exists"
    );
    let remaining = 2 - usize::from(matching > 0);
    let remaining_reason = review.declarations.first().map(|item| item.reason);
    let nonmatching_reason = if first_matches { "second" } else { "first" };
    assert!(
        review.declarations.len() == remaining
            && (matching != 1 || remaining_reason == Some(nonmatching_reason)),
        "proof: report consumes at most one matching declaration and preserves a nonmatching declaration"
    );

    review.report(path, 2, "comment");
    assert!(
        review.findings.len() == 2
            && review.findings.last().map(|finding| finding.declared) == Some(matching == 2)
            && review.declarations.len() == 2 - matching,
        "proof: a second report adds one finding and uses a separate matching declaration if one remains"
    );
    kani::cover!(matching == 0);
    kani::cover!(matching == 1);
    kani::cover!(matching == 2);
    kani::cover!(report_at_a && !same_first_path && !same_second_kind);
}
