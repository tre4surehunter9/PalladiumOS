# Users and Permissions

[Back to the README](../README.md)

## Users and Permissions
PalladiumOS boots into `login` (or OpenRC, which starts the same login: see [OpenRC](openrc.md#openrc)). A fresh disk has two accounts, `root` and `user` (uid 1000), with no passwords: set them with `passwd`; and `nobody` (uid 65534, group `nogroup`: what daemons and slock drop their privileges to; no login). Logging out returns to login. Ctrl-D at the login prompt opens the kernel shell (which runs as root), and asks for root's password first once root has one. login runs each session as a child and stays in charge, so nothing a user's shell does (like `exit 99`) can open the kernel shell.

* Each process has real, effective and saved user/group IDs and supplementary groups (`fork` copies them). Files have an owner and a group (stored in ext2 inodes).
* Permissions are enforced POSIX-style: read/write/execute for owner, group and others; search (`x`) is needed on every directory in a path; creating, removing and renaming need write permission on the directory; in sticky directories (like `/tmp`, mode 1777) only a file's owner may remove it. Root may read and write anything.
* Only the owner may `chmod` a file; only root may `chown` it to someone else. `access()` checks with the real IDs.
* Setuid/setgid programs run as the file's owner/group (`su`, `passwd` and `sudo` are setuid root); the bits are ignored on `#!` scripts.
* `sudo`: members of the `wheel` group (`root` and `user` to start with; `useradd -G wheel name` for others) run commands as root with their own password (`sudo command`, `sudo -i` for a root shell); the rules are in `/etc/sudoers` (written at boot if there's none; mode 440), which `visudo` edits and checks.
* Accounts live in `/etc/passwd`, `/etc/group` and `/etc/shadow` (mode 600). Passwords are hashed with SHA-256 crypt (`$5$salt$hash`), the standard format Linux and libc's `crypt()` use, so C programs like Dropbear can check them. Hashes in the format PalladiumOS 0.5.0 and earlier wrote (`$sha256$...`) still work; setting the password again converts them.
* Tools: `login`, `su [-] [user] [-c cmd]`, `passwd [-d] [user]`, `whoami`, `id`, `groups`, `useradd [-u uid] [-G groups] name` (new accounts get the next free uid from 1000 to 59999), `userdel [-r] name`, `chown user[:group]`, `chgrp`. `ls -l` shows owners, and the prompt shows `user@palladium:~ $` (`#` for root; the name is the hostname, from `/etc/hostname`).
