# Alpine Linux

[Back to the README](../README.md)

## Alpine Linux
PalladiumOS can run [Alpine Linux](https://alpinelinux.org)'s userland, its package manager and its packages, unchanged: Alpine builds everything against musl, dynamically linked, which is what PalladiumOS runs.

```sh
# in PalladiumOS, as root (the network and target/alpine.img are needed)
alpine                       # the first time: downloads Alpine 3.24 into /alpine, then a shell in it
apk add python3 nano         # inside it: real packages from Alpine's servers
python3                      # ...run on PalladiumOS
exit
alpine python3 -c 'print(6*7)'   # or one command at a time
```

How it works: `cargo run` attaches a third disk, `target/alpine.img` (1 GiB, sparse: created empty by `build.rs`), mounted at `/alpine`. The first `alpine` downloads Alpine's minimal root filesystem, checks it against a pinned SHA-256 (the release is GPG-signed by Alpine), and unpacks it there. Then `alpine` mounts PalladiumOS's `/proc` and `/dev` inside it and enters it with `chroot`, so Alpine has its own `/bin`, `/lib`, `/usr`, `/etc` and package database, separate from PalladiumOS's. There is no Linux kernel: Alpine's programs make their system calls to PalladiumOS (like WSL1, or a container). Packages installed with `apk` exist only inside `/alpine`; delete `target/alpine.img` to start over.
