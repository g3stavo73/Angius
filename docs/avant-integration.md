# AvanT C ABI integration

## Contract

AvanT 0.4.0 exports C ABI version 1 from `include/avant/capi/avant.h`. Angius
loads `libavant.so` (or the platform equivalent) at runtime with `libloading`.
It does not use Python, the former AvanT CLI or shell parsing.

The provider checks `avant_capi_abi_version()` before creating an engine. The
expected version is `angius::avant::EXPECTED_ABI_VERSION` (`1`).

## Build AvanT

```bash
cmake -S ../AvanT-framework -B ../AvanT-framework/build/dev -G Ninja \
  -DCMAKE_BUILD_TYPE=Debug -DAVANT_BUILD_CAPI=ON
cmake --build ../AvanT-framework/build/dev
```

The shared library is `build/dev/libavant.so` on Linux x86_64.

## Discover the library

`NativeAvanTProvider::load(None)` searches, in order:

1. `AVANT_LIBRARY_PATH` (full file path);
2. `AVANT_CAPI_LIB_DIR` (directory containing `libavant.so`);
3. the current directory and its `build/dev` and `build/release`;
4. `LD_LIBRARY_PATH`, `DYLD_LIBRARY_PATH` and `PATH`.

Set one explicitly for production:

```bash
export AVANT_CAPI_LIB_DIR=/opt/avant/lib
```

If the library is present but a symbol is missing, Angius returns a load error.
If no candidate exists, it returns `AvanTError::LibraryNotFound` with the search
list. A runtime loader path may also be needed for `libavant`'s own C++ runtime
dependencies.

On Android, `load(None)` has no candidate for the app native library directory.
Pass an explicit path from `ApplicationInfo.nativeLibraryDir`, or load
`libavant.so` through a JNI wrapper, and package `libc++_shared.so` beside it.
See [android-feasibility.md](android-feasibility.md).

## Provider trait

```rust
pub trait AvanTProvider {
    fn abi_version(&self) -> Result<u32, AvanTError>;
    fn version_json(&self) -> Result<String, AvanTError>;
    fn capabilities(&self) -> Result<AvanTCapabilities, AvanTError>;
    fn validate_ahr(&self, document: &str) -> Result<AhrValidation, AvanTError>;
    fn build_ahr(&self, document: &str) -> Result<AhrBuild, AvanTError>;
}
```

`MockAvanTProvider` implements the same trait for tests and offline use. It
labels its reports as mock data and is never selected automatically by
`MachineManager`.

## Native calls used

- `avant_capi_abi_version`
- `avant_capi_version_string`
- `avant_version_json`
- `avant_engine_create` / `avant_engine_destroy`
- `avant_engine_capabilities`
- `avant_engine_capabilities_json`
- `avant_engine_devices_json`
- `avant_engine_validate_ahr_json`
- `avant_engine_build_ahr_json`
- `avant_machine_report_json`
- `avant_machine_capacity_json`
- `avant_machine_destroy`
- `avant_string_free`

All returned strings are copied and released with `avant_string_free`. Built
machines are owned by a `NativeAhrMachine` and destroyed on drop. C++ exceptions
never cross the ABI.

## Error mapping

| AvanT status | Angius behavior |
| --- | --- |
| `OK` | typed report |
| `INVALID_ARGUMENT` | `AvanTError::NativeStatus` or a rejected build report |
| `UNSUPPORTED` | explicit rejection, never silent hardware substitution |
| `RESOURCE_EXHAUSTED` | explicit resource error |
| `UNAVAILABLE` | explicit host/backend error |
| `VERSION_MISMATCH` | `AvanTError::AbiMismatch` |
| `INTERNAL` | `AvanTError::NativeStatus` with the native message |

A build rejection still returns its `avant.ahr-build/v1` report when AvanT
provides one. `MachineManager::validate` converts `accepted=false` into
`AngiusError::Rejected` and preserves the report in the error path.

## AHNR mapping

`AhrDocument::from_machine` maps:

- vCPU topology to one artificial CPU unit;
- guest RAM to a host-backed memory space with declared provenance;
- software GPU/VRAM to an AvanT software GPU;
- storage to declarative metadata with `backing: "none"` and `required: false`;
- memory backing to `overcommit.mode = reject` or an explicit `allow` ratio.

Angius owns the actual virtual disk and QEMU devices. AvanT does not allocate
that storage; it validates the artificial hardware model and reports capacity.

## Capacity

The capacity JSON returned by `avant_machine_capacity_json` keeps `host`,
`artificial`, `backed`, `unavailable` and `execution` separate. Angius surfaces
it through `ValidationOutcome.capacity_json` and `MachineStatus.capacity_json`.
