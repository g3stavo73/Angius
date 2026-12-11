# Performance evidence

Angius reports measured lifecycle and boot timings for a named host and guest.
It does not publish a portable performance number and does not infer guest
performance from vCPU or RAM counts.

## Classification

| Item | Status |
| --- | --- |
| Guest-boot reference workload (`angius.performance/v1`) | **IMPLEMENTED** |
| Opt-in performance test | **IMPLEMENTED** and **EXECUTED** |
| Linux x86_64 TCG baseline | **EXECUTED** on one host, 3 cold boots |
| KVM baseline | **NOT EXECUTED**; KVM unavailable |
| Linux aarch64 baseline | **NOT EXECUTED** |
| Guest CPU, disk or application throughput | **NOT IMPLEMENTED** |
| Portable performance guarantee | **NOT CLAIMED** |
| Target ratio | **NOT PROPOSED** |

The raw reports, environment and summary are in
[`benchmarks/reference/README.md`](../benchmarks/reference/README.md).

## Reference workload

A cold boot of a real Alpine Linux 3.22.2 x86_64 guest:

- 2 vCPUs, 512 MiB RAM, 512 MiB raw disk;
- QEMU 10.0.13, TCG, BIOS, headless, network disabled;
- boot marker `Welcome to Alpine Linux 3.22` in the serial log;
- 3 independent cold boots;
- `boot_to_marker_ms` measured from before `start()` to the marker, including
  QEMU launch, QMP handshake and guest boot.

## Baseline

Host: Debian 13 x86_64, AMD EPYC 9B14, 4 visible logical CPUs, QEMU 10.0.13,
TCG. The host is itself virtualized.

Median of three runs:

| Metric | Median | Unit |
| --- | ---: | --- |
| `provider_load_us` | 970 | us |
| `validate_us` | 54735 | us |
| `create_us` | 1808 | us |
| `start_us` | 187310 | us |
| `status_us` | 287 | us |
| `boot_to_marker_ms` | 16512 | ms |
| `shutdown_ms` | 5059 | ms |

All three runs observed the boot marker. `shutdown_ms` includes a 5-second
graceful-shutdown timeout; the guest did not complete a graceful shutdown and
the harness forced a stop in all three runs. It is a stop-boundary measurement,
not a successful ACPI shutdown measurement.

## Rules

- Record host, QEMU version, execution mode, guest image, machine configuration,
  run count and raw reports every time.
- Keep TCG and KVM results separate.
- Do not present a boot time as guest CPU or disk throughput.
- Do not compare runs from different guest images or machine configurations.
- Do not propose a target ratio from one host, one guest and one workload.
- KVM and aarch64 results are not implied by the TCG x86_64 baseline.

## Limitations

The current baseline covers one guest image, one TCG host and one workload.
A disk-installed guest, KVM, aarch64, networking and a second host remain
unmeasured. A future workload should add a guest CPU benchmark and a sequential
disk-write test with the same methodology.
