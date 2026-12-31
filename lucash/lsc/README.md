# lsc

The lucash type checker. It finds type errors before a script runs.

```sh
cargo install lsc
lsc script.sh
```

For CI, audit and check types together:

~~~sh
lsc --ci script.sh typed.lsh
lsc --ci --verify typed.lsh
~~~

The [GitHub Action](../github-action/README.md) adds tracked-file discovery,
annotations, and optional ShellCheck.

Documentation: https://lucash.org
