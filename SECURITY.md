# Security

Report security issues privately to the maintainers rather than opening a public
issue with exploit details.

Angius treats the guest and host as separate environments. The current
foundation keeps QMP on a private Unix socket, creates runtime directories with
mode `0700`, rejects symlink disk destinations, refuses to overwrite disks
without explicit permission, requires guest artifact checksums by default, and
binds user-network forwards to loopback only.

Angius does not claim a verified isolation boundary beyond the QEMU process and
the host kernel. Do not expose the QMP socket, do not run untrusted guest images
without an independent security review, and do not disable host security
mechanisms to make virtualization work.

See [docs/limitations.md](docs/limitations.md).
