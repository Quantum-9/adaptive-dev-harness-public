lint: (gate "packages") (gate "shellcheck") (gate "shfmt") (gate "actionlint") (gate "fmt") (gate "clippy")

check: (gate "packages") (gate "shellcheck") (gate "shfmt") (gate "actionlint") (gate "deny") (gate "fmt") (gate "clippy") m0-acceptance

deny: (gate "deny")

ci: check shell-tests proofs (shell-case "m0_judge_wiring")

judge-tools: (gate "packages")
    @cargo build --locked --quiet --target-dir target -p judge

[positional-arguments]
audit base: judge-tools
    @sh scripts/audit.sh "$1"

[positional-arguments]
red-first base: judge-tools
    @sh scripts/red-first.sh "$1"

[positional-arguments]
red-matrix base: judge-tools
    @sh scripts/red-first.sh --combine "$1"

[positional-arguments]
mutants base: judge-tools
    @sh scripts/mutants.sh "$1"

[positional-arguments]
shell-case name: judge-tools
    @sh "tests/shell/${1}_test.sh"

shell-tests: judge-tools
    @sh scripts/shell-tests.sh run

proofs: (gate "packages")
    @sh tests/proof/run.sh

kani: (gate "packages")
    @sh scripts/kani.sh

tla:
    @sh scripts/tla.sh

no-skips:
    @sh scripts/shell-tests.sh no-skips

[positional-arguments]
[private]
gate name: preflight
    @sh scripts/gate.sh "$1"

[private]
preflight:
    @sh scripts/preflight.sh

[private]
m0-acceptance:
    @sh scripts/m0-acceptance-prepare.sh

ci-offline snapshot: (gate "shellcheck") (gate "shfmt") (gate "actionlint") (m0-offline-deny snapshot) (gate "fmt") (gate "clippy") m0-acceptance shell-tests proofs (shell-case "m0_judge_wiring") no-skips

[positional-arguments]
[private]
m0-offline-deny snapshot:
    @sh scripts/m0-offline-deny.sh "$1"
