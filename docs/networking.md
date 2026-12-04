# Networking and SSH

[Back to the README](../README.md)

## Networking
PalladiumOS has TCP/IP, IPv4 and IPv6: drivers for virtio-net (what `cargo run` gives QEMU, on its user network: a 50 MB download from the host takes 0.6 s, 2.2 s on the RTL8139) and the RTL8139 network card, the [smoltcp](https://github.com/smoltcp-rs/smoltcp) stack, and BSD sockets.
* `eth0` is configured by DHCP at boot (QEMU: 10.0.2.15, gateway 10.0.2.2, DNS 10.0.2.3, written to `/etc/resolv.conf`); `lo` (127.0.0.1, ::1) works with or without a card. `/etc/hosts` has `localhost`.
* Sockets: `AF_INET` TCP, UDP and raw IP: `socket`, `bind`, `listen`, `accept`/`accept4`, `connect`, `send`/`recv`(`to`/`from`/`msg`), `shutdown`, `getsockname`/`getpeername`, `setsockopt`/`getsockopt` (`SO_ERROR`), `poll`, non-blocking mode (`SOCK_NONBLOCK`, `O_NONBLOCK`, `FIONBIO`, `MSG_DONTWAIT`), `EPIPE`/`SIGPIPE`. Closing with unread data resets the connection, as on Linux.
* Raw sockets (`SOCK_RAW`, root only, as Linux needs `CAP_NET_RAW`) give packets with their IPv4 header; sent data gets a header from the kernel unless `IP_HDRINCL` is set (or the protocol is `IPPROTO_RAW`). PalladiumOS answers pings itself.
* So BusyBox's `wget`, `nslookup`, `nc`, `telnet`, `httpd` and `ping` (as root), MicroPython's `socket`, and C programs with musl's resolver work: `wget http://example.com/` downloads a page, `ping example.com` gets answers, and the host is reachable at 10.0.2.2.
* Unix-domain sockets (`AF_UNIX`), for programs on the same machine: stream and datagram, `socketpair`, names that are paths (`bind` makes the file; `connect` needs write permission on it) or abstract (`sun_path` starting with a NUL), `SO_PEERCRED`, non-blocking mode and `poll`, and passing file descriptors to another process (`SCM_RIGHTS`, arriving with the data they were sent with). A bound name is a socket file (`ls -l` shows `s`, `test -S` finds it; `open` on it fails with `ENXIO`, as on Linux).
* Netlink (`AF_NETLINK`, read-only): programs can list the interfaces, their addresses and the routes the way Linux answers, so `getifaddrs()`, BusyBox's `ip addr` / `ip link` / `ip route` and fastfetch's Local IP work. The interface `ioctl`s (`SIOCGIFNAME`, `SIOCGIFINDEX`, `SIOCGIFADDR`, `SIOCGIFMTU`, `SIOCGIFHWADDR`...) work too. Changing settings this way isn't supported.
* **IPv6**: `eth0` gets a link-local address (`fe80::` from its MAC address) and a global one from the router's advertisements (SLAAC; QEMU's user network: `fec0::/64`, its host at `fec0::2`), and `lo` has `::1`. `AF_INET6` TCP, UDP and raw ICMPv6 sockets (`ping6`), with 28-byte `sockaddr_in6` addresses; an `AF_INET6` socket talks IPv4 too, as on Linux (IPv4 peers as `::ffff:a.b.c.d`), so a server on `::` answers both. `/proc/net/if_inet6` and netlink (`ip addr`, `ip -6 route`: the networks on the link and the default route through the router) list the addresses and routes. A connected UDP socket's `getsockname` gives the address it sends from, as libc's address sorting (RFC 6724) needs: with QEMU's site-local `fec0::` address, IPv4 comes first for internet hosts, as on Linux. `test_ipv6` checks it all over loopback.
* **`ifconfig`** (BusyBox's): it lists `lo` and `eth0` with their addresses, MAC, MTU and traffic (packets and bytes, from `/proc/net/dev`, counted per interface). As root, `ifconfig eth0 down` / `up` stops and restarts its traffic, and `ifconfig eth0 ADDR netmask MASK` sets its IPv4 address by hand (the gateway is kept if it's still on the network). The interface `ioctl`s: `SIOCGIFCONF`, the `SIOCGIF*` getters (flags, address, netmask, broadcast, MTU, MAC, index, metric, map) and `SIOCSIFFLAGS`, `SIOCSIFADDR`, `SIOCSIFNETMASK`.
* **`strace`**: `strace ls /tmp`, `strace -o trace.txt cmd args`: each system call the program (and its children: `[pid N]`) makes, as it finishes: its name, arguments (paths and the data read or written as strings), and result (errors by name: `-1 ENOENT (No such file or directory)`). The kernel writes these lines itself (`prctl(PR_PALLADIUM_TRACE, fd)`), not through `ptrace` (which PalladiumOS doesn't have, so Linux's strace and gdb don't run yet).
* **Routes by hand**: `route add -net 192.168.50.0 netmask 255.255.255.0 gw 10.0.2.2`, `ip route add 192.168.60.0/24 via 10.0.2.2`, `route del`, `ip route del`, `route add default gw ...` (root only; through a gateway on eth0's network). `route -n` and `netstat -r` read `/proc/net/route`; `ip route` lists them through netlink.
* **Two network cards** (eth0 and eth1, virtio-net or RTL8139, in any mix): each gets its address by DHCP, `ifconfig`, `ip addr`, `/proc/net/dev` and the routes list both, and traffic leaves through the card whose network the destination is on (else the one with a default route; eth0 first). With QEMU, add `-netdev user,id=net1,net=10.0.3.0/24 -device virtio-net-pci,netdev=net1`.
* Not yet: more than two network cards, routes without a gateway (on the link).

## SSH
`cargo run` forwards port 2222 on your machine (localhost only) to PalladiumOS's port 22. Start the server (it's built by `tools/build-all.sh`), give the account a password or a key, and log in from your own terminal:

```sh
# in PalladiumOS, as root
passwd root                # SSH only lets accounts with a password (or a key) in
dropbear -R                # -R: make host keys in /etc/dropbear the first time

# on your machine
ssh -p 2222 root@localhost
```

With OpenRC as the init (see [OpenRC](openrc.md#openrc)), `rc-update add dropbear default` starts the server at every boot instead (its options: `/etc/conf.d/dropbear`).

You get a PalladiumOS shell in your own terminal, with its scrolling, copy and paste and window size. Keys work too: put your public key in `~/.ssh/authorized_keys` (mode 600, in a directory of mode 700). `dbclient` and `scp` connect to other machines from inside PalladiumOS.
