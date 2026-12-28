# Spec: the proof tools

Three commands, each a POSIX `sh` script, run from the root of the repository ([ADR-0026](../../docs/adr/0026-kani-and-tla-in-ci.md)):

```
sh scripts/proof-tools.sh kani|tlc [FOLDER]
sh scripts/kani.sh
sh scripts/tla.sh
```

`just kani` and `just tla` run the last two. Each of those calls `proof-tools.sh` first. FOLDER is where the tools are installed, `target/proof-tools` when it is left out. The three may read or start other files in `scripts/`, so a test copies the whole folder.

| `uname -s`-`uname -m` | Triple | `tlc` | `kani` |
|---|---|---|---|
| `Linux-x86_64` | `x86_64-unknown-linux-gnu` | yes | yes |
| `Darwin-arm64` | `aarch64-apple-darwin` | yes | yes |
| `MINGW…-x86_64`, `MSYS…-x86_64` | `x86_64-pc-windows-msvc` | yes | no: Kani has no Windows version |

A wrong argument count or word prints one usage line on stderr (`proof-tools: expected kani or tlc, and at most one folder`, `kani: expected no arguments`, `tla: expected no arguments`) and exits 2.

## `scripts/proof-tools.sh`

1. Fail with `proof-tools: unsupported platform S-M` on a platform outside the table above, and with `proof-tools: Kani does not run on Windows itself` for `kani` on Windows. A check that cannot run fails ([ADR-0028](../../docs/adr/0028-the-harness-is-the-safety-net.md)).
2. Load `.config/pins.txt` with [`pins_load`](pins.spec.md) and use the pins of the triple.
3. For each asset of the chosen tool, let DIR be `FOLDER/TOOL-V`. When `DIR/.sha256` holds exactly the pinned hash, that asset is installed: keep it and download nothing.
4. Otherwise download the asset with exactly the [curl command of setup](setup.spec.md#what-setup-does-in-this-order) into a private folder made by `mktemp -d "${TMPDIR:-/tmp}/proof-tools.XXXXXXXXXX"`, which is removed on exit. Compare its sha256 (`shasum -a 256` on macOS, `sha256sum` elsewhere) with the pin before anything is unpacked. The messages are `proof-tools: download failed: URL` and `proof-tools: sha256 mismatch for URL`.
5. Remove DIR, unpack or copy the asset into it, and write `DIR/.sha256` last. An interrupted install is therefore done again.

| Choice | Pin | URL | DIR holds |
|---|---|---|---|
| `kani` | `kani` | `https://github.com/model-checking/kani/releases/download/kani-V/kani-V-TRIPLE.tar.gz` | the archive without its top folder |
| `tlc` | `tlc` | `https://github.com/tlaplus/tlaplus/releases/download/vV/tla2tools.jar` | `tla2tools.jar` |
| `tlc` | `temurin-jre` | `https://github.com/adoptium/temurin21-binaries/releases/download/jdk-V/OpenJDK21U-jre_PLATFORM_hotspot_W.EXT`, where the `+` in V is `%2B` in the folder name and `_` in W. PLATFORM.EXT is `x64_linux`, `.tar.gz`; `aarch64_mac`, `.tar.gz`; or `x64_windows`, `.zip` | the archive without its top folder. On macOS, `java` is then in `Contents/Home/bin` |

For `kani` also, on every run:

- Let N be the first line of `DIR/rust-toolchain-version`. Run `rustup toolchain install N --profile minimal --component rust-src,llvm-tools,rustc-dev`.
- `DIR/toolchain` is a link to `toolchains/N` under the folder that `rustup show home` prints. `DIR/bin/cargo-kani` is a link to `kani-driver`, which chooses its Cargo mode by that name.
- `DIR/toolchain/bin/rustc --version` must print the line in `DIR/rustc-version`, else fail with `proof-tools: Kani's compiler is 'GOT', expected 'WANT'`.

On success print nothing and exit 0. Every failure exits 1 with its message on stderr. Output of the tools that it runs goes to `FOLDER/install.log`.

## `scripts/kani.sh`

### Proofs and planted bugs

A **word** is bounded by anything that is not a letter, a digit or `_`. Words count in comments and texts too.

- Proofs are in files named `proofs.rs`. The file that declares one starts with exactly the two lines `#[cfg(kani)]` and `mod proofs;`. Nothing can stand above them, such as a `#[path]` that loads another file, on which the next rule would not hold. The first line of a `proofs.rs` is `#![cfg(kani)]`. So no way of loading it can bring code from it into the shipped program.
- A `proofs.rs` may not change what the shipped code means. So these do not occur in it:
  - The words `mod` and `include`, which could load a shipped file a second time, with another meaning.
  - The words `impl` and `macro_rules`. A method or a macro from there can win over the one that the shipped code uses.
  - The character `#`, except in the first line and in lines with only `#[kani::proof]` or `#[kani::unwind(N)]`, N a whole number. Other attributes can replace code (`kani::stub`), start a program of ours (`kani::solver`) or give a function the name of one from a library (`no_mangle`). A text can hold `\x23` instead.
- A proof is a function without parameters in such a file. The line `#[kani::proof]` stands above its line `fn NAME() {`, with nothing but `#[kani::unwind(N)]` between them. Its name is unique in the workspace. So the script can list all proofs without asking Kani, and none can go missing unseen.
- Each of its assertions about the rule has a message that starts with `proof: ` and says the rule.
- It has at least one `kani::cover!`. Kani must be able to reach every one of them. This shows that the assumptions still allow the case that the proof is about.
- Its planted bug is `tests/kani/PACKAGE/NAME.patch`: a patch in Git's format, with paths from the repository root, that breaks the rule in the code of PACKAGE. It changes only files `crates/PACKAGE/src/**/*.rs` that HEAD has and that are [**shipped**](#shipped-files). It changes only their content: it adds, deletes, renames and copies no file, puts no link in place of one, and changes no mode.
- Above its first `diff --git` line the patch has exactly one of each of these lines:
  - `Rule: TEXT`: the rule, word for word from the source. Line breaks and repeated spaces don't count.
  - `Source: PATH`: the document that says it, a `docs/**/*.md` or `tests/**/*.spec.md` file.
  - `Limits: TEXT`: the sizes that the proof covers and what it leaves out.

### The same code in both builds

Under Kani the compiler must see the same code as in a normal build, and besides it only the `proofs.rs` files. **The code** is

- every `.rs` file in `crates/*/src/`, except each `proofs.rs`,
- every file of HEAD named `Cargo.toml`, in any letter case, and
- every other file of the copy that the compiler reads, in the normal build of all packages or under Kani, whatever its name, such as `x.txt` after `#[path = "x.txt"]`. A `proofs.rs` outside `crates/` is one of these too.

These rules hold for it:

- **`kani` and `proofs`.** These words occur only in the declaration of a `proofs.rs`, the first two lines of a file. Another module called `proofs` would mean the proofs under Kani. Two lines are allowed besides, with nothing else on them but space before the text:
  - in `crates/judge/src/mutants.rs`, because the Judge has to know the first line of a `proofs.rs`: `const PROOFS_ONLY: &[u8] = b"#![cfg(kani)]";`
  - in the root `Cargo.toml`: `unexpected_cfgs = { level = "warn", check-cfg = ["cfg(kani)"] }`. Any other use there could give Kani [settings of its own](https://model-checking.github.io/kani/usage.html#configuration-in-cargotoml).
- **Declarations.** A file that declares proofs has its `proofs.rs` in HEAD, letter by letter, under `crates/NAME/src/` and next to it. Next to `D/lib.rs`, `D/main.rs` and `D/mod.rs` is `D/proofs.rs`, so `src/a/proofs.rs` for `src/a/mod.rs`. Next to any other `D/a.rs` is `D/a/proofs.rs`, so the same file for `src/a.rs`. No other place counts, although the compiler looks for `D/proofs.rs` also for `src/bin/x.rs` and after `#[path]`. [Step 1](#what-it-runs) finds proofs and packages only by these files, so it would not see a `proofs/mod.rs` or a package with its code in `extra/`. The builds do not read every file, such as a test, an example or a program with `required-features`. So after the rules for the files that the normal build read, look at every other `.rs` file of HEAD that is not in `crates/*/src/` and not named `proofs.rs`. No line of it may start, after any space, with `mod proofs;` or `#[kani::`.
- **Conditions.** Outside these places the word `cfg` occurs only as `cfg(CONDITION)` or `cfg!(CONDITION)`, complete on one line and without a space before the bracket. CONDITION is made only of `windows`, `unix`, `test`, `target_os = "NAME"`, `not(…)`, `any(…)` and `all(…)`, none of them with empty brackets. These have the same value in both builds. Others need not: Kani builds with `panic = "abort"`, and a normal build does not.
- **Other words.** `cfg_attr`, `cfg_select`, `macro_rules`, `include`, `debug_assert`, `debug_assert_eq` and `debug_assert_ne` do not occur, except in a `Cargo.toml`. Code in a macro that only a proof calls is never compiled in a normal build. `use std::include as load;` would give a `proofs.rs` the macro without the word. What a `debug_assert!` runs is missing in a release build.
- **Escapes.** A `Cargo.toml` holds no `\`, because an escape could hide a word.

In a `.rs` file, but not in a `proofs.rs`, a text in double quotes that is made of nothing but letters, `_` and `-`, such as `"kani"` or `"cfg_attr"`, does not count. Take the allowed conditions out of a line first, because they hold such texts too.

The compiler itself says what it read. Kani's compiler writes a dependency file (`*.d`) for each crate, in any folder below `RUN/target`. There each source file has a line of its own that ends in `:`, with nothing after it. A space in a path is written as `\ `. After each run of Kani, in the files that this run wrote:

- A path without `..` that is relative, or that is below the copy, names a file of the copy. HEAD must have that path, letter by letter, because on macOS `mod proofs;` also loads a `Proofs.rs`. It may not end in `/proofs/mod.rs`. Every other path must be absolute, hold no `//` or `/./`, and be below `RUN/cargo/` or `RUN/target/` after each `NAME/..` is taken out. It is not one of ours. Any other path fails, also one of ours with `..`, such as `/proc/self/cwd/…` or `crates/p/src/../x.rs`.
- A dependency file that names a file of the copy has no line that starts with `# env-dep:`, except one that starts with exactly `# env-dep:CARGO_PKG_VERSION=`. Such a line means that `env!` or `option_env!` read a variable, under whatever name, and variables can differ between the two builds. The version of a package cannot: Cargo always sets it itself, from the `Cargo.toml` of the package. Without the `=` it was not set, so that line is refused. `CARGO_PKG_RUST_VERSION` does differ, because the copy has another `rust-version`. A variable that is not set under Kani is refused too: a shipped build can set it, as the builds of the controller do with their pins, and could then take a way that no proof has seen. So proven code lives in a package that reads no variable and depends on none of ours that does. Kani does not build the [other packages](#what-it-runs), so they may read variables.

Kani does not build every package, so a file such as `crates/p/extra/x.rs` could hold a proof that nobody runs. So look at the normal build too. After `cargo check` [without a marker](#shipped-files), take the dependency files below `RUN/build`. The rule for paths holds there with two differences: `RUN/build/` stands in place of `RUN/target/`, and a path of ours may hold `..`. Take out each `NAME/..` from it first, and use what is left, from the root of the copy, also in messages. A `..` that is still there fails. The rule for variables does not hold there. The compiler also lists a file that has `#![cfg(kani)]` at its top, but not one that it loads only on another system or only for tests.

These files never show that a file is shipped, because they also list what was only read as text.

### Shipped files

A file is **shipped** when the compiler compiles it as code in a normal build of HEAD, without Kani. Only the compiler can say that, so the script asks it with a **marker**. The command is `cargo check --locked --workspace --message-format json`, in a copy of HEAD without a planted bug, with `CARGO_TARGET_DIR` and `CARGO_BUILD_BUILD_DIR` both `RUN/build`.

1. Once, before the first run of Kani, run it without a marker. It must exit 0. So the later errors come from the markers alone, and shipped code cannot need a `proofs.rs`.
2. For each file that a planted bug changes, add a line break and the line `compile_error!("MARKER");` at its end and run it again. MARKER is 16 bytes from `/dev/urandom` as 32 hexadecimal digits, new for each file. It is in no path, variable or committed file, so no code can print it on purpose.
3. The file is shipped when the output holds `"level":"error","message":"MARKER"`. Any other result means that it is not.

Mark only one file at a time, and take the marker out again before the next one, because an error in one crate can keep Cargo from compiling another.

### What it runs

Everything runs on HEAD, not on the working tree, and outside the checkout, so that no file that is only there can help or harm. The one exception is the folder of the installed tools, FOLDER below.

- RUN is a fresh folder, made by `mktemp -d "${TMPDIR:-/tmp}/kani.XXXXXXXXXX"`. It goes away after a success. After a failure its logs stay, without the build folders.
- Remove from the environment every variable whose name starts with `GIT_`, `CARGO`, `RUST` or `KANI` in any letter case, except `RUSTUP_HOME`. Git then runs without the settings of the user and the computer and without replaced objects. `CARGO_HOME` is `RUN/cargo`. Cargo also reads `.cargo/config.toml` and `.cargo/config` in every folder above the one it runs in. When one of these is above RUN, fail.
- HEAD may hold only ordinary files (mode 100644 or 100755), because a link could lead a proof out of sight.
- HEAD may hold nothing in a folder named `.cargo`, in any letter case. Cargo reads its configuration from such a folder, and the copy would bring it along.
- HEAD may hold nothing in a folder named `target` at its root either, in any letter case. FOLDER is there. An installed tool counts as good by its `.sha256` file alone, so a tool that is committed there would run in place of the pinned one.
- A **copy** is the output of `git archive HEAD`, unpacked in a new folder under RUN. An attribute such as `export-ignore` or `export-subst` can leave files out of an archive or change them. So the first copy must hold every file of HEAD with exactly the bytes of its blob. No setting of Git's `tar.umask` takes the execute bit from a file.
- `scripts/kani.sh` does only this. It must itself have the bytes that HEAD has for it. All the rest is done by `scripts/kani-proofs.sh RUN FOLDER` **of the first copy**, with the pins and the other scripts of that copy. FOLDER is `target/proof-tools` of the checkout.

In its root `Cargo.toml` the single line `rust-version = "A.B.C"` becomes `rust-version = "A.B"`. When there is not exactly one such line, fail with `cannot find rust-version`. Every `cargo fetch`, `cargo metadata` and `cargo check` runs with `RUSTUP_TOOLCHAIN=A.B.C`, so that a committed `rust-toolchain.toml` cannot name another program as Cargo. Fetch the locked dependencies first (`cargo fetch --locked` in the first copy). Every call of Cargo and Kani after that has `CARGO_NET_OFFLINE=true`.

**No code of ours runs during a build.** A build script or a procedural macro can do everything that the user can. It could change the copy, the logs or the tools, so no other rule here would hold. Before the first build, run these two in the first copy:

- `cargo metadata --locked --no-deps --format-version 1` lists our own packages. None may have a target of the kind `custom-build` or `proc-macro`.
- `cargo metadata --locked --format-version 1` lists all packages. The `id` of each must be the `id` of one of our own packages or start with `registry+https://github.com/rust-lang/crates.io-index#`. So a path package that the workspace excludes, one outside the repository, one that `[patch]` brings in, and a package from Git or another registry are refused.

The order is: the rules for the first copy, `cargo fetch`, `cargo metadata`, `cargo check` without a marker, the rules for the files that it read, then the three steps below. Where no order is given, any fitting reason is right, and a test plants one fault.

**What this check does not see:**

- It is started from the checkout, so whatever `justfile` and `scripts/kani.sh` do before the comparison with HEAD counts, and so do the programs on `PATH`.
- It takes the list of proofs from HEAD, so it cannot see that a proof was deleted together with its planted bug, or that a proof no longer says its rule.
- A macro from a crates.io package can expand differently under Kani, such as `#[rustversion::nightly]` above a function in a shipped file. Called in a `proofs.rs`, it can also bring in an `impl` or a whole file that changes what the shipped code means.
- Shipped code is compiled, but the program need not call it, or not with the arguments or the state that a proof gives it. A package without proofs can read variables during a build, so a build that sets them can also use proven code in another way.
- Kani builds only the packages with proofs and what they depend on. A package from crates.io can then have fewer features than in a build of the whole workspace.
- A proof can notice something other than the rule, such as a line number or the text of a file, leave out the bad input with `kani::assume`, or call a function of its own that hides an imported one.
- Code can notice while it runs that Kani stops at a panic instead of unwinding.
- Kani has its own versions of some macros, such as `panic!`.
- The standard library of Kani's nightly compiler can differ a little from that of the pinned one.
- A normal build is the dev build here, so a setting for release builds in the root `Cargo.toml` is not checked.
- A proof in a file that no build reads, when it is not a `.rs` file or its line starts differently, such as `pub mod proofs;`.

What a proof says is for the [Reviewer of the proofs](../../docs/adr/0026-kani-and-tla-in-ci.md#decision). `justfile`, the scripts, every `proofs.rs`, `/tests/kani/`, the root folder `target` and every `Cargo.toml`, without which no package can be added, are [protected paths](audit.spec.md#codeowners-patterns), so a reviewer sees each change. For `tla.sh` that is the only guard of its tools. That the Judge knows proof files by the right first line is tested in the `mutants` suite.

Each Kani call may take 600 seconds. `scripts/proof-limit.sh COMMAND ARG...` sees to that on every system with a `perl` program that holds `alarm 600`. At that moment the call and its process group are killed with `KILL`, because a process can ignore `TERM`. After that, no process of that group may still run. A process that leaves the group is not reached. The pinned tools start none, and the check fails after a limit in any case. The exit status is that of the call, or 128 plus the number of the signal that ended it, so 137 after the limit. It does not use `timeout`, because its versions differ: on newer Ubuntu systems a child survived the limit.

1. **All proofs.** List the proofs in every `proofs.rs` of the first copy, in whatever folder. Then run Kani there, in one call, for each package PACKAGE that has a `proofs.rs` in `crates/PACKAGE/src/` or below, with one `--package PACKAGE` each and without `--workspace`. When there is no such package, fail with `no proofs` and no log. Kani must exit 0. Every proof must be successful with all its cover properties satisfied, and there must be at least one proof. Kani must have run every proof in the list. Then check what Kani's compiler [read](#the-same-code-in-both-builds), with the rules for the code. The number of proofs read from the log must equal the total in the last line of the log that starts with `Complete - `: `Complete - N successfully verified harnesses, 0 failures, N total.`
2. **One planted bug per proof.** The names of the proofs and of the patches must match one to one, whatever the package. Check the three lines of each patch.
3. **Each planted bug.** Show that each file that the patch changes is shipped. Apply the patch to a new copy, check the rules for `proofs.rs` files and for the code there, and run only that proof, by its full name, in PACKAGE. Afterwards check what Kani's compiler read, as in step 1. A patch could otherwise put another file in place of the `proofs.rs`. Kani must exit 1, report exactly that one proof as failed (`Verification failed for - PROOF`, and one failure in the last `Complete - ` line), and name at least one failed check whose text starts with `proof: `. A compile error, a timeout, an unwinding limit or another failed check alone is not a caught bug.

### Output

- Success: one line `NAME: RULE [SOURCE] Limits: LIMITS` per proof, then `pass kani: N proofs, N planted bugs caught`, exit 0.
- Failure: `FAIL kani: REASON` on stderr and exit 1. The reasons are below. For a reason with a star, `last 40 lines of LOG:` and those lines of the log of that call follow. The log is one file with all that the call printed on stdout and stderr, and nothing else.

| Reason | When |
|---|---|
| `PATH would change the build` | a Cargo configuration above RUN, or the first file of HEAD in a `.cargo` folder or in the root folder `target` |
| `scripts/kani.sh differs from HEAD` | its bytes are not those of HEAD |
| `PATH is not an ordinary file` | HEAD holds a link or a submodule. PATH is the first one |
| `the copy differs from HEAD` | a file is missing from the first copy, or has other bytes than its blob |
| `cannot find rust-version` | see above |
| `PATH declares proofs without a proofs.rs in the right place` | the rule about declarations, in the first copy or in a copy with a planted bug. PATH is the file with the declaration. In one file it comes before the next two |
| `PATH:LINE uses kani outside a proofs module` | the rule about `kani` and `proofs`, or the one about files that the normal build does not read, in the first copy or in a copy with a planted bug. In one file it comes before the next one |
| `PATH:LINE: FORM is not allowed here` | the first line that breaks another rule for the code, or that has a refused word in a `proofs.rs`, in the same copies. FORM is that word, `cfg` for any other condition, or `\` |
| `PATH does not start with #![cfg(kani)]` | a `proofs.rs`, in the same copies |
| `PATH:LINE is not a readable proof` | a `proofs.rs` with a `#` anywhere else, or without a line `fn NAME() {` after the attributes, in the same copies. It comes before a refused word in the same file. LINE is the first line that breaks the form |
| `could not fetch dependencies` * | `cargo fetch` failed |
| `could not read the packages` * | `cargo metadata` failed |
| `a package of ours runs code during the build` | a target of the kind `custom-build` or `proc-macro` |
| `ID is neither ours nor from crates.io` | any other package. ID is its `id`, the first one in the order of the output |
| `could not build the shipped code` * | `cargo check` without a marker failed |
| `Kani compiled PATH, which is not allowed` | a dependency file of Kani's compiler names another path than the allowed ones. PATH is as written there |
| `the normal build read PATH, which is not allowed` | the same for `cargo check` without a marker |
| `the code reads NAME during a build` | an `# env-dep:NAME` line, with or without `=VALUE` after the name, except the one that is [allowed](#the-same-code-in-both-builds) |
| `cannot read what Kani compiled` | after a run of Kani its dependency files name no `.rs` file under `crates/` |
| `cannot read what the normal build read` | the same for `cargo check` without a marker |
| `the proofs did not pass (exit S)` * | step 1's exit status S is not 0 |
| `no proofs` * | step 1 ran none |
| `NAME did not run` * | step 1: a proof in the list that Kani does not report as successful |
| `cannot read Kani's report` * | step 1's summary line is missing or disagrees |
| `NAME proves nothing: no cover property, or one that cannot happen` * | step 1 |
| `two proofs are named NAME` * | step 1 |
| `NAME has no planted bug` | step 2 |
| `tests/kani/PACKAGE/NAME.patch has no proof` | step 2 |
| `two planted bugs for NAME` | step 2 |
| `tests/kani/PACKAGE/NAME.patch needs one FIELD line` | step 2: `Rule`, `Limits` or `Source` is missing, empty or there twice |
| `the rule of NAME is not in SOURCE` | step 2. Also for a source that is missing or not allowed |
| `NAME.patch renames or copies a file` | step 3 |
| `NAME.patch changes PATH, not the code` | step 3: another path, a new file, or a file that is not shipped. Only the last one has a star |
| `cannot plant tests/kani/PACKAGE/NAME.patch` | the patch does not apply |
| `NAME did not catch its planted bug` * | step 3 |

## `scripts/tla.sh`

### Models and planted bugs

- A model is `tests/tla/MODEL.tla` with `tests/tla/MODEL.cfg`, the configuration of the real design. TLC must find no error in it.
- A configuration holds only these lines, besides blank ones: `SPECIFICATION NAME` (exactly once), `CONSTANT NAME = VALUE`, `INVARIANT NAME` and `PROPERTY NAME`, each NAME only once. Spaces and tabs may stand around the words, and nothing else may stand on the line. TLC reads words and not lines, so a second directive on a line would count too. So nothing can hide states or switch the deadlock check off.
  - NAME is a letter followed by letters, digits and `_`. It is no [keyword of TLC's configuration](https://github.com/tlaplus/tlaplus/blob/v1.7.4/tlatools/org.lamport.tlatools/src/tlc2/tool/impl/ModelConfig.java): `CONSTANT`, `CONSTRAINT`, `ACTION_CONSTRAINT` and `INVARIANT`, each also with an `S`, `INIT`, `NEXT`, `VIEW`, `SYMMETRY`, `SPECIFICATION`, `PROPERTY`, `PROPERTIES`, `TYPE`, `TYPE_CONSTRAINT`, `CHECK_DEADLOCK`.
  - VALUE is a whole number, a NAME (also `TRUE` and `FALSE`), a text in double quotes with only letters, digits, spaces, `_` and `-`, or a set of these such as `{c1, c2}`. The initial predicate is named `Init`.
- For each property NAME in `MODEL.cfg` there is `tests/tla/MODEL.NAME.planted.cfg`. It names exactly that one property. Apart from properties, spaces and blank lines it has the same lines in the same order as `MODEL.cfg`, and only the VALUE of one CONSTANT is different. That value switches one bug on.
- `tests/tla/MODEL.map` says what the model stands for, with only these lines and no blank ones:
  - `limits TEXT`, exactly once: the sizes, and what the model leaves out.
  - `property NAME SOURCE TEXT`, once for each property in `MODEL.cfg`: its rule word for word, with the same sources as a Kani proof.
  - `action NAME FILE FUNCTION`, once for each action that TLC reports: the function that does this step in the code, or that causes it in a test, such as a crash. FILE is an `.rs` file under `crates/` or `tests/` and contains `fn FUNCTION`.
  - `outside NAME REASON`, instead of an `action` line: a step that no function of ours does, such as a power cut or the operating system writing to the disk. The output names these steps on every run, so that a reviewer can refuse one.

### What it runs

First check the map. Then copy `tests/tla/` from the working tree into a fresh folder under `target/tla/` and run there, with Java and TLC by their full paths and without inherited Java options:

```
java -XX:+UseParallelGC -cp tla2tools.jar tlc2.TLC -workers 1 -coverage 1 -config CONFIG -metadir META MODEL.tla
```

Each TLC call may take 600 seconds, as for Kani. A model must exit 0 and print `Model checking completed. No error has been found.` It must also print `… states generated, N distinct states found, 0 states left on queue.` In TLC's last coverage report every action except `Init` must have a second number above 0 and one `action` or `outside` line in the map, and the map may name no other action. A planted configuration must exit 12 with `Error: Invariant NAME is violated` in the log for an invariant, or 13 with `Error: Temporal properties were violated.` for a property. Every other status, such as a parse or configuration error (150, 151) or a deadlock (11), is a failure.

### Output

In the messages below a file of `tests/tla/` stands as its name without the folder, such as `T.cfg`.

- Success: one line `MODEL: N distinct states, K actions happened. Not done by the code: NAMES. Limits: LIMITS` per model, where NAMES is `none` or the `outside` names in map order with a space between them, then `pass tla: M models, P planted bugs caught`, exit 0.
- Failure: `FAIL tla: REASON` on stderr and exit 1. For a reason that comes from TLC's log, `last 40 lines of LOG:` and those lines follow, as for Kani. In the table these reasons have a star.

| Reason | When |
|---|---|
| `no models` | there is no `tests/tla/*.tla` |
| `MODEL has no configuration` | `MODEL.cfg` is missing |
| `FILE names no property` | a configuration names none |
| `FILE has an unreadable line` | another form in a configuration or a map, a name in a map that is not made of letters, digits and `_`, such as `.*`, or a line such as `INVARIANTS A B`, `CONSTRAINT C` or `SPECIFICATION Spec CHECK_DEADLOCK FALSE`, or a configuration without exactly one `SPECIFICATION` or with the same property twice |
| `MODEL has no map` | `MODEL.map` is missing |
| `MODEL.map states no limits` | see above |
| `MODEL.map names NAME twice` | a property or an action |
| `MODEL.map names NAME, which MODEL.cfg does not check` | a property |
| `MODEL.map gives no rule for NAME` | a property without a line |
| `the rule of NAME is not in SOURCE` | as for Kani |
| `NAME is not in FILE` | an action whose FILE is not an allowed path |
| `FILE has no function FUNCTION` | also when FILE is missing |
| `MODEL.map does not say which code does NAME` * | an action that TLC reports |
| `NAME of MODEL never happens` * | an action whose second number is 0 |
| `MODEL has no action` * | TLC reports none |
| `MODEL.map names NAME, which is no action of MODEL` * | see above |
| `cannot read the state count of MODEL` * | see above |
| `MODEL did not pass (exit S)` * | see above |
| `NAME of MODEL has no planted bug` | the planted configuration is missing |
| `FILE has no model or property` | a `.cfg` file that belongs to nothing above |
| `FILE has no model` | the same for a `.map` file |
| `FILE must name only NAME` | a planted configuration checks something else |
| `FILE must differ from MODEL.cfg in one CONSTANT line` | see above |
| `NAME of MODEL did not catch its planted bug (exit S)` * | see above |

## Test conventions

- The runner is `tests/shell/proof_tools_test.sh`, run as `just shell-case proof_tools` in the `kani` job. The cases with a fake platform and the `tla.sh` cases run on every system. Only the `kani.sh` cases are left out on Windows. The runner follows the shell rules of [gate.spec.md](gate.spec.md)'s test conventions.
- Put fake `curl`, `rustup`, `cargo`, `uname`, `sha256sum` and `shasum` first on PATH, and build small fake archives whose `cargo-kani` or `java` prints a chosen log and exits with a chosen status. Each case has a fresh temporary repository. No case uses the network, and none needs a tool that [setup](setup.spec.md) does not ask for, such as `zip`.
- Whether a file is shipped, and which packages there are, comes from the real Cargo on a small workspace without outside dependencies. The fake `cargo` hands `metadata` and `check` to it, and writes a chosen output only in cases about a failing or odd command. The fake `cargo-kani` also writes a dependency file below `CARGO_TARGET_DIR`, for each package that it is asked for and each of ours that this one depends on, and for all of them after `--workspace` or without `--package`. The calls after `cargo fetch` must fail in the fakes when `CARGO_NET_OFFLINE` is not `true`, also `metadata`.
- Required named cases for planted bugs. Each of the first group first passes in the same workspace with a patch for a shipped file, so that no other fault explains the refusal.
  - Refused with `NAME.patch changes PATH, not the code`: `file_that_no_mod_line_loads_is_not_shipped`, `file_that_is_only_read_as_text_is_not_shipped` (`include_str!`), `file_behind_a_test_module_is_not_shipped`, `file_of_a_package_outside_the_build_is_not_shipped`, `file_named_only_in_a_dependency_file_is_not_shipped` (the fake `check` also writes a `*.d` file that names it), `patch_that_adds_the_mod_line_for_a_helper_fails`, `patch_that_adds_a_file_fails`, `other_error_does_not_make_a_file_shipped` (the fake `check` fails with MARKER as a warning, as part of a longer message, and only in `rendered`)
  - Refused with `PATH:LINE: FORM is not allowed here`: `forbidden_word_in_the_code_fails` (each FORM, in a comment, in a planted copy, `r#cfg(panic = "abort")`, `cfg (windows)`, a condition over two lines, `panic = "abort"`, `feature = "x"`, `debug_assertions`), `forbidden_word_in_a_proofs_file_fails` (each of the four), `escape_in_a_manifest_fails`, `condition_in_a_manifest_fails` (`[target.'cfg(panic = "abort")'.dependencies]`)
  - Refused with `PATH:LINE is not a readable proof`: `other_attribute_in_a_proofs_file_fails` (`#[path = "x.rs"]`, `#[kani::stub(a, b)]`, `#[kani::stub_verified(a)]`, `#[kani::solver(bin = "x")]`, `#[kani::should_panic]`, `#[unsafe(no_mangle)]`)
  - Refused with `PATH:LINE uses kani outside a proofs module`: `kani_settings_in_the_root_manifest_fail` (also in `cargo.toml`), `other_module_named_proofs_fails`, `kani_inside_a_cfg_attr_fails`, `file_that_only_kani_reads_is_checked` (a `.txt` file and a file outside `crates/`), `file_that_only_the_normal_build_reads_is_checked` (a package without proofs loads it with `#[path]`, and it holds `#![cfg(kani)]` and a proof: `crates/p/extra/x.rs`, a `.txt` file, a file in `crates/p/tests/` and one outside `crates/`), `text_above_a_declaration_fails` (in HEAD and in a planted copy: `#[path = "x.rs"]` directly above, above a blank line, to a file that another module ships, and before a comment over two lines, also `#![allow(dead_code)]`), `proof_that_no_build_reads_fails` (another package with a proof passes, and Kani is never started: `crates/p/tests/x.rs` starts with a declaration and there is no other file, so LINE is 2, and `crates/p/examples/x.rs` holds a proof, so LINE is that of `#[kani::proof]`)
  - Refused with `PATH declares proofs without a proofs.rs in the right place`, while another package with a proof passes, and before Kani starts except in a planted copy:
    - `proofs_folder_outside_src_fails`: `[lib] path = "extra/lib.rs"`, which declares proofs, and a failing proof in `extra/proofs/mod.rs`
    - `proofs_file_outside_src_fails`: the same with `extra/proofs.rs`
    - `proofs_folder_in_src_fails`: `src/lib.rs` declares proofs, and `src/proofs/mod.rs` holds only `#[path = "../../extra/x.rs"]` and `mod x;`. The failing proof is in `extra/x.rs`, because the word `kani` in `src/proofs/mod.rs` has a reason of its own
    - `proofs_file_of_another_module_fails`: `src/lib.rs` and `src/a.rs` declare proofs, and there is only `src/proofs.rs`
    - `declaration_that_a_planted_bug_adds_fails`: at the top of a shipped file without a `proofs.rs`
  - Each with its own reason from the table: `code_that_only_builds_under_kani_fails`, `path_that_is_not_allowed_fails` (`/proc/self/cwd/…`, `..`, `limit/proofs/mod.rs`, and `limit/proofs.rs` where HEAD has `limit/Proofs.rs`, the last two without a declaration), `variable_read_during_a_build_fails` (with a value, which only the build under Kani has, without one, which a shipped build can still set, `CARGO_PKG_VERSION` without a value, `CARGO_PKG_RUST_VERSION`, `CARGO_PKG_VERSION_MAJOR`, `cargo_pkg_version`, another variable after the allowed line, and a variable without a value in a second package that has proofs, and in one without proofs that a package with proofs depends on), `package_that_is_not_ours_fails` (excluded in and outside `crates/`, through `[patch]`, from Git), `build_script_and_procedural_macro_of_ours_fail`, `missing_dependency_files_of_kani_fail`, `missing_dependency_files_of_the_normal_build_fail`, `path_that_the_normal_build_may_not_read_fails` (a package without proofs loads a file outside the copy, by its absolute path and with `..`), `head_without_a_package_with_proofs_fails` (no file declares any: `no proofs`, and Kani is never started)
  - `committed_toolchain_file_does_not_choose_cargo` (the fakes record `RUSTUP_TOOLCHAIN`)
  - Controls that pass: `proofs_next_to_their_declarations_pass` (one package with `src/lib.rs` and `src/proofs.rs`, `src/a.rs` and `src/a/proofs.rs`, `src/b/mod.rs` and `src/b/proofs.rs`, another with `src/main.rs` and `src/proofs.rs`), `allowed_conditions_and_quoted_words_pass` (each condition, `cfg!(target_os = "macos")`, `"kani"`, `"cfg-clippy"`, `cfg_value`, the two allowed lines, and the word `kani` in `crates/*/tests/`), `shipped_files_in_every_place_pass` (`src/lib.rs`, `src/main.rs`, `src/bin/x.rs`, a nested module, `#[path = "NAME.rs"]`), `package_version_read_during_a_build_passes` (`# env-dep:CARGO_PKG_VERSION=1.0.0` in a dependency file that names a file of the copy), `variables_and_paths_of_other_packages_pass`, `package_without_proofs_may_read_a_variable` (a second package of ours, which no package with proofs depends on, reads one with `option_env!` and a file with `include_str!("../../../x.txt")`. The fake `cargo-kani` records that it was asked only for the package with proofs), `patch_that_changes_two_shipped_files_passes`
- A test of the time limit starts a process that ignores `TERM`. It puts a `perl` first on PATH that hands its arguments to the real one, with `alarm 1` in place of `alarm 600`.
- Kani 0.68.0's log for one proof is as follows. A planted bug adds a line `Failed Checks: "proof: …"`, prints `VERIFICATION:- FAILED` and ends with the lines `Verification failed for - identity::proofs::red_is_needed` and `Complete - 0 successfully verified harnesses, 1 failures, 1 total.`

```
Checking harness identity::proofs::red_is_needed...

VERIFICATION RESULT:
 ** 0 of 4 failed

 ** 1 of 1 cover properties satisfied


VERIFICATION:- SUCCESSFUL
Verification Time: 0.0149079s

Manual Harness Summary:
Complete - 1 successfully verified harnesses, 0 failures, 1 total.
```

- TLC's coverage report for a model with the actions Step and Never, of which only Step happens, is as follows. During a long run TLC prints it several times. On Windows every line ends in CRLF.

```
The coverage statistics at 2026-12-22 18:53:01
<Init line 5, col 1 to line 5, col 4 of module T>: 1:1
  line 5, col 9 to line 5, col 13 of module T: 1
<Step line 6, col 1 to line 6, col 4 of module T>: 3:3
  line 6, col 9 to line 6, col 13 of module T: 3
<Never line 7, col 1 to line 7, col 5 of module T>: 0:0
  line 7, col 10 to line 7, col 15 of module T: 4
<Small line 12, col 1 to line 12, col 5 of module T>
  line 12, col 10 to line 12, col 15 of module T: 4
End of statistics.
7 states generated, 4 distinct states found, 0 states left on queue.
```

- Cover every row of both reason tables, every message of `proof-tools.sh`, a changed asset that is never unpacked, an interrupted install, and a second run without downloads.
- The real tools run in the `kani` and `tla` jobs.
