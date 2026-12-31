# lsc

The lucash type checker. It finds type errors before a script runs.

```sh
cargo install lsc
lsc script.sh
```

Experimental standalone Bash output for supported forms (no Lucash runtime):

```sh
lsc --target bash script.lsh > script.sh && bash script.sh
```

Unsupported runtime features are rejected.

Documentation: https://lucash.org
