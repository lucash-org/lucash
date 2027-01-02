# lucash

Gradual typing for Bash. `lucash` is a bash-compatible shell that checks typed scripts before they run.

```sh
cargo install lucash
lucash --version
```

`lsc`, the type checker, is a separate crate: `cargo install lsc`.

The `lv` and `lvx` commands are other names of the `lucash` binary. After install:

```sh
ln -sf lucash ~/.cargo/bin/lv
ln -sf lucash ~/.cargo/bin/lvx
```

Documentation: https://lucash.org
