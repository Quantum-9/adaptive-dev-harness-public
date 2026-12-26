lint: (gate "packages") (gate "shellcheck") (gate "shfmt") (gate "actionlint") (gate "fmt") (gate "clippy")

check: (gate "packages") (gate "shellcheck") (gate "shfmt") (gate "actionlint") (gate "deny") (gate "fmt") (gate "clippy") (gate "nextest")

deny: (gate "deny")

ci: check shell-tests proofs (shell-case "m0_judge_wiring") (shell-case "linux_sandbox")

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

ci-offline snapshot: (check-offline snapshot) shell-tests (m0-offline-proofs snapshot) (shell-case "m0_judge_wiring") m0-offline-hook-routing no-skips

check-offline snapshot: (gate "packages") (gate "shellcheck") (gate "shfmt") (gate "actionlint") (m0-offline-deny snapshot) (gate "fmt") (gate "clippy") (gate "nextest")

[positional-arguments]
[private]
m0-offline-proofs snapshot: (gate "packages")
    @sh tests/proof/run.sh --offline-snapshot "$1"

[private]
m0-offline-hook-routing:
    @sh tests/shell/m0_offline_hook_test.sh "$PWD/.githooks/pre-push"

[positional-arguments]
[private]
m0-offline-deny snapshot: (gate "packages")
    @sh scripts/m0-offline-deny.sh "$1"
