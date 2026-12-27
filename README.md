# Lucash: Gradual typing for Bash

A Bash script can fail in production because a variable was left unquoted, a function got the wrong number of arguments, or a port was the word `http` instead of a number. An agent can write a script that you want checked before the first line runs. Lucash is a Bash shell with gradual typing: start with a Bash script, check it, then add types one function at a time.

`lsc` checks scripts before they run. You can start without changing shells: `lsc --audit script.sh` reads an existing Bash script and does not execute it. After you add types, `lsc` reports a bad number or a wrong argument count. At runtime, the Lucash shell checks values that come from user input and command output. For typed functions, `lsc --verify` uses Z3 to prove supported contracts or show a counterexample. It does not prove arbitrary Bash scripts.

[Try it in your browser](https://play.lucash.org/) · [Get started](https://lucash.org/docs/getting-started/) · [Documentation](https://lucash.org/docs/)

> **Status: early.** The Bash compatibility score is 2,766 of 3,671 cases (75.3%), estimated from the test suite's known-failure and skip markers, not a measured execution pass rate. The goal is 95%. See the [latest release](https://github.com/lucash-org/lucash/releases/latest) and the [language spec](docs/lucash/language.md).

## Problems it solves

These are the failures people actually hit, and the check that catches each one.

**An unquoted variable split a path.** Save this as `copy-release.sh`:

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

The audit also flags a function assignment that can overwrite a caller, and an unquoted argument to `rm`, `mv`, `cp`, `cd`, `chmod`, `curl`, or `ssh`. Quote the expansion, then run the audit again.

**A function got the wrong number of arguments, or a bad number.** Plain Bash does not check that. After you add one type, `lsc` does:

```console
$ lsc keep-days.sh
keep-days.sh:6:6: error: argument 1 of `keep` must be a number, but "thirty" is not a number
```

```console
$ lsc scale.lsh
scale.lsh:4:1: error: `scale` takes 2 arguments, but the call gives 1
scale.lsh:5:1: error: `scale` takes 2 arguments, but the call gives 3
```

**An agent wrote a script, and you want it checked before it runs.** Put `# typed: strong` on the file. Lucash then checks the whole file before the first line. A strong file that splits `$service`, stores `"30s"` in a `number`, passes `"--replicas=3"` to a `number` parameter, and calls `scale api 50` stops like this:

```console
$ lucash rollout.lsh
rollout.lsh:7:19: error: `$service` can split into words; put it in double quotes
rollout.lsh:10:1: error: `timeout` must be a number, but the value is "30s"
rollout.lsh:11:11: error: argument 2 of `scale` must be a number, but "--replicas=3" is not a number
rollout.lsh:12:1: error: call of `scale` breaks `requires replicas >= 1 && replicas <= 20` (line 5)
lucash: rollout.lsh is strong and has 4 type errors. No line ran.
```

Lucash checks the script. It does not sandbox the commands the script runs.

## When to use Lucash, and when not to

Use Lucash when you want to keep writing Bash, check an existing script, then add types, contracts, and proofs one function at a time.

Do not use Lucash as a replacement for an OS sandbox. Lucash checks the script, not what each command does. `rm -rf "$dir"` is still valid. Run untrusted agents in a sandbox as well. [Guardrails for agents](https://lucash.org/docs/agents/) lists what Lucash catches and what it misses.

[ShellCheck](https://www.shellcheck.net/) is the right tool for Bash lint. Lucash adds types, contracts, and proofs. You can run both.

If you only need to process JSON, use `jq`.

## Start with an existing Bash script

You do not need to switch shells or add types first. Install `lsc`, then audit a script you already have:

```console
$ lsc --help
usage: lsc [--verify] [--level LEVEL] [--strict] [--strong] [--] FILE...
       lsc --audit [--] FILE...
```

```console
$ lsc --audit copy-release.sh
copy-release.sh:5:4: error: [unsafe-split] `$src` can split into multiple arguments to `cp`. Put it in double quotes
copy-release.sh:5:9: error: [unsafe-split] `$dest` can split into multiple arguments to `cp`. Put it in double quotes
```

`--audit` parses each file as Bash. It does not translate Lucash syntax, run commands, or follow `source`. After you quote the `cp` arguments, the same audit exits with status 0 and prints nothing.

Then add one type. The callers stay Bash. Save this as `keep-days.sh`:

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

Change `keep thirty` to `keep 30`. `lsc` then prints nothing and exits with status 0. The [typing steps](#add-types-one-step-at-a-time) below add types to a health-check function the same way.

## Quickstart

Install Lucash with Homebrew, on macOS or Linux:

```sh
brew install cardmagic/tap/lucash
```

Homebrew installs `lucash`, `lsc`, `lv`, and `lvx`. `lv` and `lvx` are other names of the `lucash` binary.

Or download a release binary from [GitHub Releases](https://github.com/lucash-org/lucash/releases). Each release has archives for macOS and Linux on ARM64 and x86-64, plus a checksum file. Without Homebrew you can also run the install script on macOS or on Linux with glibc:

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://lucash.org/install.sh | sh
```

That script installs the four commands in `~/.local/bin`. Put that folder on `PATH`. Then, in a clean directory, save `copy-release.sh` from the section above and audit it:

```console
$ lsc --audit copy-release.sh
copy-release.sh:5:4: error: [unsafe-split] `$src` can split into multiple arguments to `cp`. Put it in double quotes
copy-release.sh:5:9: error: [unsafe-split] `$dest` can split into multiple arguments to `cp`. Put it in double quotes
$ echo $?
1
```

Quote `"$src"` and `"$dest"`, audit again, then add one type in `keep-days.sh` and run `lsc`:

```console
$ lsc --audit copy-release.sh
$ echo $?
0
$ lsc keep-days.sh
keep-days.sh:6:6: error: argument 1 of `keep` must be a number, but "thirty" is not a number
$ echo $?
1
```

Fix the call to `keep 30`. `lsc keep-days.sh` then exits with status 0. `lucash keep-days.sh` prints:

```console
keeping 7 days
keeping 30 days
```

More install options, including a source build, are on [Get started](https://lucash.org/docs/getting-started/).

## From error to fix

These diagnostics are copied from `lsc` on the examples in this README. `lsc` prints type errors and audit findings to standard output. A type error or audit finding exits with status 1. Invalid usage exits with status 2.

| What `lsc` printed | What to change |
|---|---|
| `` [unsafe-split] `$dest` can split into multiple arguments to `cp`. Put it in double quotes `` | Quote the expansion: `cp "$src" "$dest"`. |
| `` [missing-local] `target` can overwrite a caller’s variable or a global. Declare it with `local target` `` | Declare the name with `local` before you assign it. |
| `` argument 1 of `keep` must be a number, but "thirty" is not a number `` | Pass a number, or change the parameter type if the value is meant to be text. |
| `` `scale` takes 2 arguments, but the call gives 1 `` | Pass every required argument, or give a parameter a default. |
| `` `timeout` must be a number, but the value is "30s" `` | Store a number, such as `30`, or change the declared type. |
| `` `$service` can split into words; put it in double quotes `` | In a strong file, quote the expansion: `"$service"`. |
| `` call of `scale` breaks `requires replicas >= 1 && replicas <= 20` `` | Change the call, or change the contract if the bound is wrong. |

`lsc --audit` is for existing Bash. A file that already uses Lucash types is checked with `lsc`, not `--audit`.

## Lucash and ShellCheck

ShellCheck and Lucash solve different problems. Run both.

ShellCheck reports Bash lint, including unquoted expansions. On the unquoted `copy-release.sh` above, ShellCheck reports `SC2086` for `$dest`, `$src`, and the second `$dest`. Lucash `--audit` reports the `cp` splits. After you add a `number` parameter, `lsc` reports `"thirty"` as a bad argument. ShellCheck does not know that parameter type. Lucash does not replace ShellCheck's lint rules.

## CI

Install Lucash in the job, then run `lsc`. A finding exits with status 1, which fails the job. This workflow uses the install script:

```yaml
name: Check shell scripts
on:
  pull_request:

jobs:
  lsc:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - name: Install Lucash
        run: |
          curl --proto '=https' --tlsv1.2 -fsSL https://lucash.org/install.sh | sh
          echo "$HOME/.local/bin" >> "$GITHUB_PATH"
      - name: Audit Bash and type-check Lucash files
        run: |
          sh_files=$(git ls-files '*.sh')
          lsh_files=$(git ls-files '*.lsh')
          status=0
          if [ -n "$sh_files" ]; then
            lsc --audit $sh_files || status=1
          fi
          if [ -n "$lsh_files" ]; then
            lsc $lsh_files || status=1
          fi
          exit "$status"
```

On a clean checkout with a quoted `copy-release.sh` and a typed `keep-days.lsh` whose calls pass numbers, both `lsc` commands exit with status 0. After `keep thirty` is added, `lsc keep-days.lsh` prints the number error above and exits with status 1.

To prove contracts in CI, install Z3 and run `lsc --verify`. Without Z3, `lsc --verify` prints a skip note.

## Tests

[lest](https://github.com/lucash-org/lest) is the test framework for Lucash. Import it with `gh:lucash-org/lest@^0`:

```bash
#!/usr/bin/env lucash
# typed: strong
import { describe, it, expect } from "gh:lucash-org/lest@^0"

describe "math" do
  it "adds two numbers" do
    expect "$((2 + 3))" to-be 5
  done
done
```

```console
$ lucash math.test.lsh
✓ math > adds two numbers

1 passed, 0 failed, 0 skipped
```

The first run fetches the package into the cache. Later runs use the cache. `lvx gh:lucash-org/lest@^0` runs each `*.test.lsh` file in the current folder:

```console
$ lvx gh:lucash-org/lest@^0
 ✓ math.test.lsh (1 tests) 403ms

 Test Files  1 passed (1)
      Tests  1 passed (1)
   Duration  412ms
```

The duration depends on the machine. See the [lest README](https://github.com/lucash-org/lest) for the rest of the API.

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

Run `lsc` to catch the invalid port before the script runs.

```console
$ lsc check-hosts
check-hosts:6:12: error: argument 2 of `check` must be a number, but "http" is not a number
```

**Step 3. Add typed data and loops.** `const`, `var`, and `for (… of …)` declare and walk typed values. Bash lines such as `if … then … fi` still work inside them.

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

The last line is a method call only because `const` declared `web`. Without that declaration, `web.each` is an ordinary command name, as in bash.

A block over several lines can also use `do` and `done`, the words of a bash loop. Lucash changes only the first line, and bash finds the end of the block:

```bash
#!/usr/bin/env lucash
const hosts: string[] = ["web1", "web2"]
hosts.each do |h|
  awk -v host="$h" '{
    print host ": " $2
  }' "$h.log"
done
```

## How new keywords extend Bash

A few new keywords turn on Lucash syntax. All other text is Bash.

| Keyword | What it adds to Bash | Example |
|---|---|---|
| `function name(…): type` | Named parameters with types, and a return type | `function check(host: string, port: number = 80): boolean { … }` |
| `const`, `var` | Declared values with types: strings, numbers, integers, booleans, arrays, and records | `const hosts: string[] = ["web1", "web2"]` |
| `local name: type` | A type on a bash variable. Each later assignment checks it, also from `read` | `local count: number = 0` |
| `type` | Named types | `type Service = { host: string, port: number }` |
| `for (const … of …)` | A loop over a typed value | `for (const host of hosts) { … }` |
| `if (…)`, `while (…)` | Conditions with lucash expressions | `if (replicas > 2) { … } else { … }` |
| A declared name | Methods on a value that `const` or `var` declared | `web.each { \|h\| ./deploy.sh "$h" }`, or `do \|h\| … done` over several lines |
| `import`, `export` | Modules, each with its own names | `import { check } from "./hosts.lsh"` |
| A call with a block | The function gets the block and decides when it runs. The name is an import, or a typed function of the file whose last parameter is a `block` | `retry 3 do … done`, or `retry 3 { ./deploy.sh web1 }` on one line |
| `requires`, `ensures` | A contract: conditions on the arguments and on the outcome of a typed function | `requires replicas >= 1` |
| `needs` | A command that the script needs, in a range of versions. Lucash checks it before the first line runs | `needs jq ">=1.7"` |

If a Bash script uses a keyword such as `const` as a command name, Lucash can interpret it as a declaration. See [Bash compatibility](#bash-compatibility).

`lucash --posix-bash` turns the keywords and the gate off, so the shell reads each program as bash. Put the flag before the script name or `-c`. After the script name, it is an argument of the script. With the flag, `const x = 1` runs a command named `const`.

## Three levels of checking

1. **Before execution.** `lsc` catches type errors and broken contracts it can evaluate from the script. Lucash checks strict and strong files before running the first line. Strong mode also rejects `eval` and unquoted expansions that can split into words.
2. **With proofs.** `lsc --verify` asks Z3 to prove supported contracts or show a counterexample. A skipped check leaves the contract unproven.
3. **At runtime.** Lucash checks types and contracts when a function receives values from user input or command output.

Suppose `scale` accepts 1 to 20 replicas and `scale_up` adds one to the current count. If `current >= 1 && current < 20`, can the next count exceed 20?

With `current: number`, Z3 finds a counterexample. A count of 19.5 becomes 20.5. Change the parameter to `current: integer` and keep the same bounds. Z3 can then prove that the call satisfies the contract. See [Contracts](#contracts).

## Checking agent-written scripts

An agent wrote this rollout script. In strong mode, Lucash catches all four mistakes before the first line runs.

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

A valid script can still run `rm -rf "$dir"`. Run agents in a sandbox to limit what their commands can do.

## Conditions

`if (expression)` and `while (expression)` take a lucash expression. The value must be a `boolean`. Lucash does not change other values into a `boolean`. A line without `) {` after the condition stays bash, so `if (cd /tmp && ls); then` keeps its bash meaning.

```lucash
#!/usr/bin/env lucash
var replicas: number = 2
if (replicas > 2) {
  echo "many"
} else if (replicas == 2) {
  echo "two"
} else {
  echo "few"
}

var left: number = 3
while (left > 0) {
  echo "web$left"
  left=$((left - 1))
}

if (replicas > 2) { echo "big" } else { echo "small" }
```

That script prints `two`, then `web3`, `web2`, `web1`, then `small`. A whole `if` or `while` can be on one line. In that form, each body is bash text.

## Expressions and JSON

The value of a `const` or `var` is a lucash expression. The same expressions appear in `if` and `while` conditions, in method arguments, in arrow functions, and in `requires` and `ensures` clauses. Section 4 of the [spec](docs/lucash/language.md) lists each form.

```lucash
#!/usr/bin/env lucash
const ports: number[] = [80, 443]
const sum = ports.reduce((total, port) => total + port)
const fallback = null ?? 8080
const size = 3 > 2 ? "large" : "small"
place=world
const greeting = "${place}: ${2 * 21} ${1 > 2}"
echo "$sum $fallback $size"
echo "$greeting"
```

That script prints `523 8080 large` and `world: 42 false`.

`+` joins two strings or adds two numbers. Lucash does not change a value of one kind into another kind, so `"3" + 1` is an error. `${expression}` in a lucash string gives the text of the value. An array or a record gives its JSON text.

`${name@J}` gives the JSON text of a variable, as compact JSON on one line. Bash rejects the `J` operator, so the form is free. A `const` or `var` keeps numbers, booleans, `null`, and nested values. A bash variable gives a JSON string, an array of strings, or an object of strings. An unset name gives `null`.

```lucash
#!/usr/bin/env lucash
const hosts: string[] = ["web1", "web2"]
const ports: Record<string, number> = { web1: 8080 }
echo "${hosts@J}"
echo "${ports@J}"
echo "${missing@J}"
```

That script prints `["web1","web2"]`, `{"web1":8080}`, and `null`.

A typed `const` or `var` converts text with an expansion, because outside data comes in there. JSON text becomes an array or a record:

```lucash
text='["web1", "web2"]'
const hosts: string[] = "$text"
echo "${#hosts[@]} ${hosts[1]}"
```

That script prints `2 web2`. More on methods, fields, and narrowing is in the [language spec](docs/lucash/language.md) and on [lucash.org](https://lucash.org/docs/).

## Types and narrowing

A type can be `string`, `number`, `integer`, `boolean`, `null`, `block`, a literal such as `"build" | "deploy"`, an array `T[]`, `Record<K, V>`, an object type `{ host: string; port?: number }`, a union, `any`, or `unknown`. `type Name = T` names a type. `lsc` checks the value of each `const` or `var` with a type, the literal arguments of typed calls, the number of arguments of a typed call, and the types that it infers for bash words. Use `integer` for a whole number in the signed 128-bit range (decimal digits, optional sign, no fractional spelling). Each integer is a number. The runtime checks typed inputs, and `lsc --verify` models integer parameters as integral values.

`lsc` narrows a name in an `if` branch. `typeof x == "kind"` keeps the members of that kind. `x != null` removes `null`. `} else {` uses the opposite condition. Narrowing exists only in `lsc`. The runtime still checks each value against the declared type. A branch on one line does not narrow.

```lucash
var port: number | null = null
if (port != null) {
  const next: number = port
} else {
  const missing: null = port
}
```

Without the `if`, `lsc` reports the assignment:

```console
$ lsc narrow-bad.lsh
narrow-bad.lsh:2:1: error: `next` must be a number, but the value is number | null
```

## Blocks on calls

A function can take a block as its last argument. The function decides when the block runs, and how often. A block on a call starts after a name that `import` bound, or after a typed function of the file whose last parameter is a `block`.

`retry.lsh`:

```lucash
export function retry(times: number, body: block): boolean {
  for ((attempt = 1; attempt <= times; attempt++)); do
    "$body" && return 0
  done
  return 1
}
```

```lucash
#!/usr/bin/env lucash
import { retry } from "./retry.lsh"

retry 3 do
  curl -sf "http://web1/health"
done

retry 2 { ./deploy.sh web1 }
```

The `block` type checks that the argument names a function. A call without a block stops at runtime with `` `retry` needs a block: add `do … done` ``. `lsc` reports that the call of `retry` has no block. A `block` parameter can come after a rest parameter.

## Split a script into modules

`export` marks the public names of a file. `import` loads the file once and binds only the names that it lists. Each other name in the module stays private, so two modules can each have a function named `log`.

`hosts.lsh`:

```bash
export function check(host: string, port: number = 80): boolean {
  curl -sf "http://$host:$port/health" > /dev/null
}
```

`check-hosts`:

```bash
#!/usr/bin/env lucash
import { check } from "./hosts.lsh"

check web1 8080 || echo "web1 is down" >&2
check web2 8081 || echo "web2 is down" >&2
```

A path that starts with `./` or `../` is relative to the file that imports it. `import * as hosts from "./hosts.lsh"` binds each export with a prefix, for example `hosts.check web1`.

`lsc` checks each call to an imported function with the signature in the module. It also reports each name that an import lists and the module does not export. A declaration file, such as `hosts.d.lsh` for `hosts.lsh`, gives the types of the exports of a module. The runtime does not read declaration files.

A `.d.lsh` file can also give the types of external commands. `lsc` then checks a call of that command the same way as a call of a typed function. The runtime does not check the arguments or the output of an external command.

`tools.d.lsh`:

```lucash
command nproc(): number
command sleep(seconds: number): boolean
command jq(...arguments: string[]): string
```

```lucash
import "./tools.d.lsh"

local cores: number = $(nproc)
sleep soon
```

```console
$ lsc deploy.lsh
deploy.lsh:4:7: error: argument 1 of `sleep` must be a number, but "soon" is not a number
```

A project can also list declaration files in `declarations` of the `[types]` table of `lucash.toml`.

## Use packages

A package is a git repository with version tags. An import names a package with `gh:` for GitHub or `git:` for any git host, and a semver range. The lest example is in [Tests](#tests).

The first run fetches the highest tag that matches into the cache, `~/.cache/lucash`, through the module proxy, and it checks the hash of the files against the checksum log. Later runs use the cache, so they need no network. In a project with a `lucash.toml`, `lucash.lock` records the version and the hash of each package. If a tag changes after the lock, the run stops.

[`lanoda`](https://github.com/lucash-org/lanoda) (`lucash-org/lanoda`) is a Lean 4 NDJSON checker written in Lucash. Import it with `gh:lucash-org/lanoda@^0`. After `curl -fsSLO https://lucash.org/audit-quotientSound.ndjson`, `lucash check-quot.lsh` prints:

```console
Assumption: Quot.sound (type 101)
Checked 1 theorem(s), 1 axiom assumption(s)
```

A package can ship a compiled WebAssembly module. See [the extension package format](docs/lucash/language.md#1072-webassembly-extension-packages).

`needs` states a command that the file needs. Lucash checks each `needs` line before the first line of the file runs, and it stops with an install hint if the command is missing or its version does not match. Lucash does not install commands.

```lucash
needs jq ">=1.7"
needs git
```

When `jq --version` reports `1.6.0`:

```console
$ lucash deploy.lsh
deploy.lsh:1: error: needs jq ">=1.7": jq --version gives 1.6.0; install a matching version with a package manager, such as brew, apt, or mise
```

`lv` and `lvx` are other names of the `lucash` binary. Homebrew and the install script install them. After a cargo install, make them with the symlinks in [Get started](https://lucash.org/docs/getting-started/). `lv help` prints each command.

Section 10 of the [spec](docs/lucash/language.md) gives the details.

## The standard library

The standard library ships inside lucash. Its version is the version of lucash, and it needs no network. A script imports a module with `std:`. The first module, `std:cli`, turns a command line into a call of a typed function, so the signature is the command-line interface:

```bash
#!/usr/bin/env lucash
# typed: strong
import { run-cli } from "std:cli"

function main(host: string, replicas: number = 3, dry_run?: boolean): boolean {
  ./deploy.sh "$host" "$replicas"
}

run-cli main "$@"
```

```console
$ deploy web1 --replicas 5 --dry-run
deployed web1 with 5 replicas
$ deploy web1 --replicas three
deploy: --replicas must be a number, but "three" is not a number
usage: deploy HOST [--replicas NUMBER] [--dry-run]
$ deploy --help
usage: deploy HOST [--replicas NUMBER] [--dry-run]

options:
  --replicas NUMBER  default: 3
  --dry-run
  -h, --help
```

Use `time` to time a whole command. Use `std:prof` to see which parts of a script take the most time. Try this from the root of this repository.

```bash
#!/usr/bin/env lucash
# typed: strong
import { profile, measure } from "std:prof"

const files: string[] = ["README.md", "CONTRIBUTING.md"]
profile do
  measure batch do
    for (const file of files) {
      measure count { grep -c '^#' "$file" }
    }
  done
done
```

The counts of lines that start with `#` go to stdout. The [profile report](docs/lucash/language.md#122-stdprof) goes to stderr.

For tools that construct and structurally rewrite expression trees, the experimental `std:terms` module provides a bounded, typed arena in the current shell:

```bash
# typed: strong
import * as terms from "std:terms"
terms.open 10000
const x = terms.variable(0)
const atom = terms.opaque(42)
const result: terms.RewriteResult = terms.substitute(x, atom, 100)
const row = terms.read(result.term)
const value = row.left
echo "$value" # 42
terms.close
```

The [terms module](docs/lucash/language.md#123-stdterms-experimental) describes its fuel, capacity, recursion limits and single-shell lifetime. These are structural rewrites, not a proof checker.

## Contracts

A typed function can have a contract. Put each clause on its own line between the signature and the `{` of the body:

- `requires condition`: each call must meet the condition. The condition can use the parameters.
- `ensures condition`: the function must meet the condition when it returns. `status` is the exit status. For the return type `boolean`, `result` is `true` if the status is 0. For another return type, `result` is the output of the function, the value that `$(name args)` gives.

```bash
#!/usr/bin/env lucash
function scale(service: string, replicas: number): boolean
  requires service != ""
  requires replicas >= 1 && replicas <= 20
  ensures result || status == 3
{
  ./scale-service "$service" "$replicas"
}

scale web 3
scale web 0
```

The runtime checks each clause at each call. A broken `requires` clause is the fault of the caller, so the error is at the call. A broken `ensures` clause is the fault of the function, so the error is at the clause. Each stops the script with status 2.

```console
$ lucash scale-web
scaled web to 3
scale-web:11: error: call of `scale` breaks `requires replicas >= 1 && replicas <= 20` (line 4)
```

`lsc` finds the same error before the script runs, because the arguments of the call are literal text.

```console
$ lsc scale-web
scale-web:11:1: error: call of `scale` breaks `requires replicas >= 1 && replicas <= 20` (line 4)
```

For a strong file, `lsc --verify script.lsh` can prove postconditions and call-site preconditions across symbolic inputs. Install Z3 and put `z3` on `PATH` to enable proofs. A counterexample shows the failing clause and input values. A skip note means a check remains open, including when Z3 is missing. The runtime still checks every call. See [contract verification](docs/lucash/language.md#265-checking-contracts-with-lsc---verify).

```lucash
# typed: strong
# scale.lsh
function scale(replicas: number): boolean
  requires replicas >= 1 && replicas <= 20
{
  ./scale-service web "$replicas"
}

function scale_up(current: number): boolean
  requires current >= 1
{
  const next: number = current + 1
  scale "$next"
}
```

```console
$ lsc --verify scale.lsh
scale.lsh:13:3: error: cannot prove `requires replicas >= 1 && replicas <= 20` at call of `scale` (line 4) (exact reals); counterexample: current=20, next=21
```

Change the clause on `scale_up` to `requires current >= 1 && current < 20` and run `lsc --verify scale.lsh` again. Z3 finds a fractional input that gives a fractional replica count:

```console
$ lsc --verify scale.lsh
scale.lsh:13:3: error: cannot prove `requires replicas >= 1 && replicas <= 20` at call of `scale` (line 4) (exact reals); counterexample: current=(/ 39.0 2.0), next=(/ 41.0 2.0)
```

Keep that clause and change `current: number` to `current: integer`. The verifier then reports:

```console
scale.lsh:13:3: note: proven `requires replicas >= 1 && replicas <= 20` at call of `scale` (line 4) (exact reals, excluding runtime rounding and overflow)
```

This proves the range of the argument. It says nothing about what `./scale-service` does.

## Audit existing Bash scripts

Run `lsc --audit script.sh helpers.sh` to check plain Bash without running it or adding types. The [audit rules](docs/lucash/language.md#246-auditing-bash-with-lsc---audit) flag possible scope leaks, unquoted arguments to commands such as `rm` and `curl`, and dynamic operations such as `eval`.

For example, save `clean() { target=$1; rm -- $target; }` in `clean.sh`.

```console
$ lsc --audit clean.sh
clean.sh:1:11: error: [missing-local] `target` can overwrite a caller’s variable or a global. Declare it with `local target`
clean.sh:1:28: error: [unsafe-split] `$target` can split into multiple arguments to `rm`. Put it in double quotes
```

With `clean() { local target=$1; rm -- "$target"; }`, the name stays local and a path with spaces stays one argument. The audit exit status is 0 for a clean scan, 1 for findings or file errors, and 2 for invalid usage.

## Strict and strong files

A `# typed:` line sets the level of a file. Put it on line 1, or on line 2 after the shebang. Bash reads the line as a comment.

| Level | What `lsc` also reports |
|---|---|
| `# typed: strict` | Each function without a typed signature. Each new name without `var`, `const`, or a type on `local` or `declare`. `$1` or `$@` in a typed function. An environment variable without a type where the file reads it first. |
| `# typed: strong` | All the strict errors. Also `eval` and `source`, an unquoted expansion that can split into words, a command name from an expansion, an indirect name such as `${!name}`, and an import of a module that is not strict or strong. |

At both levels, lucash checks the whole file before it runs. If `lsc` finds an error, lucash prints the errors, runs no line of the file, and exits with status 2.

To set a lowest level for each file of a project, put `level = "strict"` in the `[types]` table of a `lucash.toml` file in the project folder. To set it for each file of one run, use `lucash --strict`, `lucash --strong`, `lsc --strict`, `lsc --strong`, `lsc --level strong`, or `LUCASH_LEVEL=strong`. A `# typed: off` line turns `lsc` off for one file, unless a lowest level is set. The highest requested level applies. Unknown `lsc` options encountered before help, version, or the terminator exit with status 2; help and version return immediately. Use `--` before filenames that start with a dash.

A strict file:

```bash
#!/usr/bin/env lucash
# typed: strict
check() {
  curl -sf "http://$1:$2/health" > /dev/null
}

port=8080
check web1 "$port"
```

```console
$ lucash check-hosts
check-hosts:3:1: error: function `check` has no typed signature
check-hosts:7:1: error: `port` has no declared type; declare it with var or const
lucash: check-hosts is strict and has 2 type errors. No line ran.
```

A strong file that imports `hosts.lsh` from the section above:

```bash
#!/usr/bin/env lucash
# typed: strong
import { check } from "./hosts.lsh"

const hosts: string[] = ["web1", "web2"]
for (const host of hosts) {
  check $host || echo "$host is down" >&2
}
```

```console
$ lucash check-hosts
check-hosts:3:1: error: module "./hosts.lsh" is not strict or strong; add `# typed: strict` to it
check-hosts:7:9: error: `$host` can split into words; put it in double quotes
lucash: check-hosts is strong and has 2 type errors. No line ran.
```

To fix the file, add `# typed: strict` on line 1 of `hosts.lsh` or write `hosts.d.lsh`, and write `"$host"`. A `number` cannot split, so an expansion of a `number` needs no quotes.

To allow one error, put `# lsc-expect-error: <reason>` on the line before it. If that line has no error, the comment itself is an error, so an old comment cannot stay after a fix.

## How lucash is different

Lucash is a shell, not a compiler. You run lucash as your shell and as your script interpreter. Plain bash is valid lucash: syntax starts only after a lucash keyword, so you add types to one function at a time. `lsc` finds type errors before a script runs. `lsc --verify` can prove contracts with Z3, or show a counterexample. The runtime also checks each declared type where outside data comes in.

Typed projects such as [Amber](https://github.com/amber-lang/Amber) and [Lash](https://github.com/crainsaw/lash) compile a new language to bash. [Oils](https://oilshell.org/release/latest/doc/ysh-vs-shell.html) keeps types in a separate language mode. Lucash keeps the types on the Bash you already have. Bash compatibility is not complete yet: see [Bash compatibility](#bash-compatibility).

## Bash compatibility

The goal is that 95% of the bash test cases pass. Not all cases pass yet. Each case without a `skip` marker runs in real bash and in lucash, and the harness compares stdout, stderr, and the exit status. A case with a `known_failure` or `skip` marker does not count as a pass.

[lucash.org](https://lucash.org/#compatibility) shows the score of the newest release and the areas with the most cases that do not pass yet. `just compat-score` estimates compatibility by counting cases without known-failure or skip markers; `just compat` executes the cases against real Bash. The estimated score is not a substitute for the measured test results.

## Build and test

```bash
just setup                      # git hooks and cargo tools
just check                      # the fast gate: format, lint, tests, guardrails
just compat                     # the bash compatibility score
cargo run -p lucash-shell       # the shell; it reads ~/.bashrc, then ~/.lucashrc
cargo run -p lsc -- check-hosts # the type checker
```

To install `lucash`, `lsc`, `lv`, and `lvx` in `~/.cargo/bin`:

```bash
cargo install --locked --path lucash/lucash-shell
cargo install --locked --path lucash/lsc
ln -sf lucash ~/.cargo/bin/lv
ln -sf lucash ~/.cargo/bin/lvx
```

lucash reads `~/.bashrc` and then `~/.lucashrc`. It keeps its history in `~/.lucash_history` and reads `~/.config/lucash/config.toml`.

Agents and contributors: read [lucash/AGENTS.md](lucash/AGENTS.md) first. Issues and pull requests belong on [lucash-org/lucash](https://github.com/lucash-org/lucash).

## Get started

Install lucash with Homebrew, on macOS or Linux:

```sh
brew install cardmagic/tap/lucash
```

Or run the install script, or download a release binary from [GitHub Releases](https://github.com/lucash-org/lucash/releases). Other install methods, including cargo, are on [lucash.org](https://lucash.org/docs/getting-started/).

Then run `lucash`. It reads `~/.bashrc` and then `~/.lucashrc`, so it picks up your bash setup as it is. Put the settings that are only for lucash in `~/.lucashrc`.

### Vim

`lucash/editors/vim` is a vim package. It colors bash and the lucash forms, and it sets the `lucash` filetype for these files:

- `*.lsh` files and `~/.lucashrc`.
- A file with a `lucash` shebang.
- A file with `# typed: <level>` on line 1, or on line 2 after a shebang.

To install it from a clone of this repository:

```sh
mkdir -p ~/.vim/pack/lucash/start
ln -s "$PWD/lucash/editors/vim" ~/.vim/pack/lucash/start/lucash
```

## Use the shell

lucash reads `~/.bashrc`, then `~/.lucashrc`. Aliases, functions, `PS1`, `PROMPT_COMMAND`, job control, and programmable completion work as they do in bash.

Some bash features are still missing, including `select`, `wait -n`, `disown`, and some traps.

## Build with the engine

A program, such as an agent runtime, can embed the bash engine of lucash, run shell text, and inspect the result. The embeddable API is `brush_core::Shell`. The `lucash` binary is the `lucash-shell` crate: it turns on lucash keywords, types, and packages, then starts that engine.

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

| Crate | What it provides |
|---|---|
| `lucash-shell` | The `lucash` binary. `lv` and `lvx` are other names of that binary. |
| `lsc` | The lucash type checker. |
| `lucash-syntax` | Translates lucash forms into bash before the parser reads the text. |
| `lucash-runtime` | Runtime type checks and the lucash builtins. |
| `lucash-lv` | Package imports, the cache, `lucash.lock`, and the `lv` commands. |
| `brush-core` | The shell runtime: expansion, execution, jobs, and the `Shell` API. |
| `brush-parser` | Tokenizer and parser for bash and lucash syntax. |
| `brush-builtins` | The standard builtins. |
| `brush-interactive` | Line editing, highlighting, suggestions, and completion. |
| `brush-shell` | The shell entry point that `lucash-shell` starts. |

## The bash engine

The bash engine of lucash comes from [brush](https://github.com/reubeno/brush), an independent bash-compatible shell written in Rust and released under the MIT license. Lucash is built on brush. Lucash is a separate project: it is not affiliated with the brush project or with GNU Bash, and this page does not speak for either.

Lucash merges upstream brush often.

## Community and contributing

Lucash is [lucash-org/lucash](https://github.com/lucash-org/lucash). File a bug or a feature request on [GitHub issues](https://github.com/lucash-org/lucash/issues). Open a pull request against `main`. Read [lucash/AGENTS.md](lucash/AGENTS.md) before you change the code, and follow the [code of conduct](CODE_OF_CONDUCT.md).

## License

Released as open source under the [MIT license](LICENSE).
