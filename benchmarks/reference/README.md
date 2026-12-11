# Angius reference guest boot baseline

**Status:** first published baseline, 2026-12-11. One host, one guest image,
one backend mode. This is evidence, not a portable performance guarantee.

## Reference workload

The first workload is a cold boot of a real guest, not a mock and not a
synthetic score:

- guest: Alpine Linux 3.22.2 x86_64 virt ISO;
- ISO SHA-256: `b6c45d69829b1b0416ada798353805099d57b8bef9093b85a8319fe5373595d5`;
- 2 vCPUs, 512 MiB guest RAM, 512 MiB raw disk;
- QEMU 10.0.13, TCG execution, BIOS firmware, headless, network disabled;
- marker: a serial line containing `Welcome to Alpine Linux`.

The measured interval for `boot_to_marker_ms` starts before `MachineManager::start()`
and ends when the serial log contains the marker. It includes QEMU launch, the
QMP handshake and guest boot. `start_us` isolates the `start()` call itself.

## Baseline host

| Item | Value |
| --- | --- |
| Host | Debian GNU/Linux 13 (trixie), x86_64 |
| CPU | AMD EPYC 9B14, 4 logical CPUs visible |
| QEMU | 10.0.13 (Debian `1:10.0.13+ds-0+deb13u1`) |
| Backend | QEMU TCG; KVM not used |
| Runs | 3 cold boots |
| AvanT | Release C ABI library from `build/perf` |

The host is itself virtualized. TCG numbers are not a KVM baseline and are not
a claim about bare-metal performance.

## Command

```bash
AVANT_CAPI_LIB_DIR=/path/to/AvanT-framework/build/perf \
ANGIUS_TEST_ISO=/path/to/alpine-virt-3.22.2-x86_64.iso \
ANGIUS_TEST_ISO_SHA256=b6c45d69829b1b0416ada798353805099d57b8bef9093b85a8319fe5373595d5 \
ANGIUS_PERF_OUT="$PWD/benchmarks/reference/2026-12-11-linux-x86_64/run-1.json" \
cargo test --release --test performance_reference -- --ignored --nocapture
```

Run the command three times, changing `run-1.json` to `run-2.json` and
`run-3.json`.

## Results

Median of three runs:

| Metric | min | median | max | Unit |
| --- | ---: | ---: | ---: | --- |
| `provider_load_us` | 906 | 970 | 1091 | us |
| `validate_us` | 54205 | 54735 | 54809 | us |
| `create_us` | 1781 | 1808 | 1888 | us |
| `start_us` | 183877 | 187310 | 190316 | us |
| `status_us` | 269 | 287 | 399 | us |
| `boot_to_marker_ms` | 16507 | 16512 | 16514 | ms |
| `shutdown_ms` | 5059 | 5059 | 5059 | ms |

All three runs observed the marker `Welcome to Alpine Linux 3.22`.

`shutdown_ms` is the time from requesting graceful shutdown with a 5-second
timeout to the machine reaching `Stopped`. In all three runs the graceful
request timed out and the harness forced a stop, so this is a stop-boundary
measurement, not a successful ACPI shutdown measurement.

## Files

```text
2026-12-11-linux-x86_64/
  environment.txt   host, guest, QEMU and machine configuration
  summary.csv       min/median/max over the three runs
  run-1.json        raw report with marker and timings
  run-2.json
  run-3.json
```

The JSON files contain temporary serial-log paths from the run. Those
directories are removed when the test's temporary directory is dropped; the
raw report still records the observed marker text and timing.

## Target ratio

No target ratio is proposed. A single TCG host, a single guest image and one
boot workload cannot define a meaningful target. A target would need a named
KVM host or bare-metal baseline, repeated runs on another host, and a
separate guest CPU/disk throughput workload.

## Limitations

- This measures boot time, not guest CPU throughput, disk throughput or
  application performance.
- TCG is the only mode exercised here. KVM was unavailable.
- The guest is an ISO live boot. A disk-installed guest will have different
  timings.
- A 5-second shutdown timeout is part of the workload, not a performance
  guarantee.
