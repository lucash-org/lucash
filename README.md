# Lucash: Gradual typing for Bash

[![CI](https://github.com/lucash-org/lucash/actions/workflows/ci.yaml/badge.svg?branch=main)](https://github.com/lucash-org/lucash/actions/workflows/ci.yaml?query=branch%3Amain)
[![Downloads](https://img.shields.io/github/downloads/lucash-org/lucash/total)](https://github.com/lucash-org/lucash/releases)
[![License](https://img.shields.io/github/license/lucash-org/lucash)](LICENSE)
[![OpenSSF Scorecard](https://api.securityscorecards.dev/projects/github.com/lucash-org/lucash/badge)](https://scorecard.dev/viewer/?uri=github.com/lucash-org/lucash)

A Bash script can fail in production because a variable was left unquoted, a function got the wrong number of arguments, or a port was the word `http` instead of a number. An agent can write a script that you want checked before the first line runs. Lucash is a Bash shell with gradual typing: start with a Bash script, check it, then add types one function at a time.

`lsc` checks scripts before they run. You can start without changing shells: `lsc --audit script.sh` reads an existing Bash script and does not execute it. After you add types, `lsc` reports a bad number or a wrong argument count. At runtime, the Lucash shell checks values that come from user input and command output. For typed functions, `lsc --verify` uses Z3 to prove supported contracts or show a counterexample. It does not prove arbitrary Bash scripts.

[Try it in your browser](https://play.lucash.org/) · [Get started](https://lucash.org/docs/getting-started/) · [Documentation](https://lucash.org/docs/)

> **Status: early.** The Bash compatibility score is 2,766 of 3,671 cases (75.3%), estimated from the test suite's known-failure and skip markers, not a measured execution pass rate. The goal is 95%. See the [latest release](https://github.com/lucash-org/lucash/releases/latest) and the [language spec](docs/lucash/language.md).

## Install

Install Lucash with Homebrew, on macOS or Linux:

```sh
brew install cardmagic/tap/lucash
```

Without Homebrew, run the install script:

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://lucash.org/install.sh | sh
```

Each [GitHub release](https://github.com/lucash-org/lucash/releases) also publishes checksummed archives. Homebrew installs `lucash`, `lsc`, `lv`, and `lvx`. With a Rust toolchain, `cargo install lucash` installs the shell, and `cargo install lsc` installs the type checker. Cargo and Vim are on [Get started](https://lucash.org/docs/getting-started/).

## Check a script you already have

Save this as `copy-release.sh`:

```sh
#!/usr/bin/env bash
src=$1
dest=$2
mkdir -p $dest
cp $src $dest
echo "copied $src"
```

`lsc` on that plain Bash file prints nothing. `lsc --audit` reports the unquoted `cp` arguments:

```console
$ lsc --audit copy-release.sh
copy-release.sh:5:4: error: [unsafe-split] `$src` can split into multiple arguments to `cp`. Put it in double quotes
copy-release.sh:5:9: error: [unsafe-split] `$dest` can split into multiple arguments to `cp`. Put it in double quotes
```

`--audit` parses each file as Bash. It does not run commands or follow `source`. Quote `"$src"` and `"$dest"`, then run the audit again. A clean scan exits with status 0 and prints nothing.

## Add one type

The callers stay Bash. Save this as `keep-days.sh`:

```sh
#!/usr/bin/env bash
function keep(days: number) {
  echo "keeping $days days"
}
keep 7
keep thirty
```

```console
$ lsc keep-days.sh
keep-days.sh:6:6: error: argument 1 of `keep` must be a number, but "thirty" is not a number
```

Change `keep thirty` to `keep 30`. `lsc` then prints nothing and exits with status 0.

## Problems it solves

An agent wrote a script, and you want it checked before it runs. Put `# typed: strong` on the file. Lucash then checks the whole file before the first line:

```bash
#!/usr/bin/env lucash
# typed: strong
# rollout.lsh
function scale(service: string, replicas: number): boolean
  requires replicas >= 1 && replicas <= 20
{
  ./scale-service $service "$replicas"
}

const timeout: number = "30s"
scale web --replicas=3
scale api 50
```

```console
$ lucash rollout.lsh
rollout.lsh:7:19: error: `$service` can split into words; put it in double quotes
rollout.lsh:10:1: error: `timeout` must be a number, but the value is "30s"
rollout.lsh:11:11: error: argument 2 of `scale` must be a number, but "--replicas=3" is not a number
rollout.lsh:12:1: error: call of `scale` breaks `requires replicas >= 1 && replicas <= 20` (line 5)
lucash: rollout.lsh is strong and has 4 type errors. No line ran.
```

## When to use Lucash, and when not to

Use Lucash when you want to keep writing Bash, check an existing script, then add types, contracts, and proofs one function at a time.

Do not use Lucash as a replacement for an OS sandbox. Lucash checks the script, not what each command does. `rm -rf "$dir"` is still valid. Run untrusted agents in a sandbox as well. [Guardrails for agents](https://lucash.org/docs/agents/) lists what Lucash catches and what it misses.

[ShellCheck](https://www.shellcheck.net/) reports Bash lint, including unquoted expansions: on the unquoted `copy-release.sh` above it reports `SC2086` for `$dest` in `mkdir`, and for `$src` and `$dest` in `cp`. `lsc --audit` reports only the two `cp` arguments, because its split check covers `rm`, `mv`, `cp`, `cd`, `chmod`, `curl`, and `ssh`. Lucash adds types, contracts, and proofs, so after a `number` parameter `lsc` reports `"thirty"` as a bad argument, and you can run both tools. If you only need to process JSON, use `jq`.

## From error to fix

These diagnostics come from `lsc` on the examples in this README. A type error or audit finding exits with status 1. Invalid usage exits with status 2. `lsc --audit` is for existing Bash.

| What `lsc` printed | What to change |
|---|---|
| `` [unsafe-split] `$dest` can split into multiple arguments to `cp`. Put it in double quotes `` | Quote the expansion: `cp "$src" "$dest"`. |
| `` argument 1 of `keep` must be a number, but "thirty" is not a number `` | Pass a number, or change the parameter type if the value is meant to be text. |
| `` `timeout` must be a number, but the value is "30s" `` | Store a number, such as `30`, or change the declared type. |
| `` `$service` can split into words; put it in double quotes `` | In a strong file, quote the expansion: `"$service"`. |
| `` call of `scale` breaks `requires replicas >= 1 && replicas <= 20` `` | Change the call, or change the contract if the bound is wrong. |

## Add types one step at a time

**Step 1. Plain Bash.** Lucash runs this function unchanged.

```bash
check() {
  curl -sf "http://$1:$2/health" > /dev/null
}

check web1 8080 || echo "web1 is down" >&2
```

**Step 2. Add types to the function.** The callers do not change. Each argument is still text, as in Bash. The runtime checks that `port` is a number, and `boolean` is the exit status.

```bash
function check(host: string, port: number = 80): boolean {
  curl -sf "http://$host:$port/health" > /dev/null
}

check web1 8080 || echo "web1 is down" >&2
check web1 http
```

```console
$ lsc check-hosts
check-hosts:6:12: error: argument 2 of `check` must be a number, but "http" is not a number
```

**Step 3. Add typed data and loops.** `const`, `var`, and `for (… of …)` declare and walk typed values.

```bash
#!/usr/bin/env lucash
const hosts: string[] = ["web1", "web2", "db1"]
var ports: Record<string, number> = { web1: 8080, web2: 8081, db1: 5432 }

function check(host: string, port: number = 80): boolean {
  curl -sf "http://$host:$port/health" > /dev/null
}

for (const host of hosts) {
  if ! check "$host" "${ports[$host]}"; then
    echo "$host is down" >&2
  fi
}

const web = hosts.filter(h => h.startsWith("web"))
web.each { |h| ./deploy.sh "$h" }
```

`web.each` is a method call only because `const` declared `web`. A block over several lines can use `do` and `done`; see [Data, loops, and blocks](https://lucash.org/docs/data-and-blocks/).

## CI

Use the [Lucash audit GitHub Action](lucash/github-action/README.md) to
automatically discover tracked Bash and Lucash scripts, audit hazards and
check types without running scripts. ShellCheck and Z3 are optional. The
preview builds the pinned action checkout; a published checker that supports
CI mode can instead be selected by exact release tag.

For other CI systems, install a compatible checker and run:

~~~sh
lsc --ci scripts/deploy.sh scripts/check.lsh
~~~

For older releases, run `lsc --audit` on ordinary Bash files and `lsc` on
Lucash files separately. A finding exits with status 1, which fails the job.

## Learn more

| Topic | Where |
|---|---|
| Install, Vim, and other install methods | [Get started](https://lucash.org/docs/getting-started/) |
| Keywords, types, functions, and variables | [Keywords](https://lucash.org/docs/keywords/), [Types](https://lucash.org/docs/types/), [Typed functions](https://lucash.org/docs/typed-functions/), [Typed variables](https://lucash.org/docs/typed-variables/) |
| Conditions, expressions, JSON, loops, and blocks | [Control flow](https://lucash.org/docs/control-flow/), [Data, loops, and blocks](https://lucash.org/docs/data-and-blocks/) |
| Contracts and `lsc --verify` | [Contracts](https://lucash.org/docs/contracts/) |
| Modules: `export` and `import`, each file with its own names | [Modules](https://lucash.org/docs/modules/) |
| Packages: `lv` packages with semver ranges and a SHA-256 `lucash.lock` | [Packages](https://lucash.org/docs/packages/) |
| Standard library | [Standard library](https://lucash.org/docs/standard-library/) |
| Tests: `lest` unit tests | [Tests](https://lucash.org/docs/tests/) |
| Strict and strong files, `lsc`, and agents | [Levels](https://lucash.org/docs/levels/), [lsc](https://lucash.org/docs/lsc/), [Guardrails for agents](https://lucash.org/docs/agents/) |
| Build with the engine | [Build with the engine](https://lucash.org/docs/embedding/) |
| Language spec and agent index | [docs/lucash/language.md](docs/lucash/language.md), [lucash.org/llms.txt](https://lucash.org/llms.txt) |

## How lucash is different

Lucash is a shell first. Plain bash is valid lucash: syntax starts only after a lucash keyword, so you add types to one function at a time. `lsc` finds type errors before a script runs. `lsc --verify` can prove contracts with Z3, or show a counterexample. The runtime also checks each declared type where outside data comes in.

For machines where only Bash is installed, the experimental portable target emits
standalone Bash for a supported subset of Lucash:

```sh
lsc --target bash script.lsh > script.sh && bash script.sh
```

The compiler checks the original source, preserves supported preconditions as
Bash guards, and refuses unsupported runtime features instead of silently
removing their checks. No Lucash runtime is needed by the emitted script.
Explicitly opt in to `--erase-types` to omit runtime type and contract
validation after checking the original source; keep production-critical guards
in ordinary Bash. See the [portable Bash target](docs/lucash/language.md#247-compiling-to-standalone-bash)
for the supported forms and limits.

Typed projects such as [Amber](https://github.com/amber-lang/Amber) and [Lash](https://github.com/crainsaw/lash) compile a new language to bash. [Oils](https://oilshell.org/release/latest/doc/ysh-vs-shell.html) keeps types in a separate language mode. Lucash keeps the types on the Bash you already have.

## Bash compatibility

The goal is that 95% of the bash test cases pass. Not all cases pass yet. `just compat-score` measures the score from real behavior: each case that is not skipped runs in real bash and in the shell, and the harness compares stdout, stderr, and the exit status. The measurement runs `lucash`, `lucash --posix-bash`, patched brush, and pristine upstream brush against the same pinned bash, on a frozen corpus of cases and on the current suite. A skipped case does not run, and it does not count as a pass. `just compat` runs the cases against real bash with their `known_failure` markers.

[lucash.org](https://lucash.org/#compatibility) shows the score of the newest release and the areas with the most cases that do not pass yet.

Lucash ships a fix of bash behavior as a small compat patch on top of upstream brush. When upstream gets the same behavior, the weekly upstream sync retires the patch. [lucash/compat/README.md](lucash/compat/README.md) tells how the patch queue works.

## Build and test

```bash
just setup                      # git hooks and cargo tools
just check                      # the fast gate: format, lint, tests, guardrails
just compat-score               # the bash compatibility score, from real behavior
cargo run -p lucash             # the shell; it reads ~/.bashrc, then ~/.lucashrc
cargo run -p lsc -- check-hosts # the type checker
```

A program can embed the bash engine. The embeddable API is `brush_core::Shell`:

```rust
let mut shell = brush_core::Shell::builder().build().await?;

let result = shell
    .run_string(
        r#"greet() { echo "Hello, $1!"; }; greet world"#,
        &brush_core::SourceInfo::default(),
        &shell.default_exec_params(),
    )
    .await?;

assert!(result.is_success());
```

The crate list is on [Build with the engine](https://lucash.org/docs/embedding/).

## Community and contributing

The bash engine of lucash comes from [brush](https://github.com/reubeno/brush), an independent bash-compatible shell written in Rust and released under the MIT license. Lucash is built on brush. Lucash is a separate project: it is not affiliated with the brush project or with GNU Bash, and this page does not speak for either.

Lucash is [lucash-org/lucash](https://github.com/lucash-org/lucash). File a bug or a feature request on [GitHub issues](https://github.com/lucash-org/lucash/issues). Open a pull request against `main`. Read [lucash/AGENTS.md](lucash/AGENTS.md) before you change the code, and follow the [code of conduct](CODE_OF_CONDUCT.md).

## License

Released as open source under the [MIT license](LICENSE).
