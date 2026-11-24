# Verification record

## Windows x64, 2026-11-24

DoInstall 0.3.0 was built using the repository's Cargo-only wrappers, Rust 1.95.0,
and an isolated Microsoft CRT/Windows SDK toolset with Rust's LLVM linker. No
SDK registration or persistent compiler PATH change was needed.

Commands run from the checkout root:

```powershell
.\build.cmd build
.\build.cmd verify --test workflow --filter current_
.\build.cmd verify --test online --filter online_
.\build.cmd verify
```

The source gate checks formatting, all-target strict Clippy, native executable
inspection, shim integrity, Git whitespace, unit tests and native integration
tests. The final full gate passed all 188 test executions; focused runs passed
11 activation tests and three online-policy/package tests. Activation cases cover
first install, repeat/update, retained
installer execution, manual selection, unknown targets/directories, interrupted
junction renames, pre/post-activation validation, initial failure cleanup,
timeouts, selective configuration preservation including read-only files, and
receipt-safe removal. Online cases validate and package without network access,
reject conflicting/unsafe policy, and verify guarded repeatable delivery,
filename changes and refusal of unexpected staging files.

Registry tests use isolated keys beneath HKCU\Software, never environment keys.
They exercise ordering, duplicate removal, preservation of unexpanded entries and
registry types, and idempotency. The elevation decision distinguishes access
denial from ordinary configuration or I/O errors.

The PowerShell consumer's DoTask `verify` and `create-installer` tasks passed
using the inspected prebuilt tools. Its standalone executable downloaded the
official PowerShell 7.7.0 Windows x64 ZIP, verified the published SHA-256, installed
into a disposable root, activated `current`, and executed `pwsh.exe --version`.
Repeated installation and execution of the retained installer reused the verified
payload and retained the same application build. Retained uninstall removed the
junction and executables and preserved the configured configuration file.

Both persistent user and machine PATH values were compared before/after actual
acceptance, including their registry types, and were unchanged. No active
PowerShell installation was installed, replaced or removed. Native acceptance
always supplied an explicit disposable root and `--set add-to-path=false`.

Live UAC consent/cancellation, real system PATH writes, Windows ARM64, and native
Linux/macOS execution were not exercised. Online acquisition and current-junction
activation currently target native Windows x64; existing platform behavior is
covered by applicable portable/unit tests but is not native acceptance on those
other platforms. Publication/signing/remote CI were not performed.

## Form, PATH precedence and shortcut follow-up (Windows x64, 2026-11-24)

`build.cmd build` and `build.cmd verify` passed after restoring the themed form
for online/current installers. The full gate passed 195 test executions,
including form PATH consent/CLI opt-out controls, modal confirmation default-No
and Escape behavior, worker consent/disconnection, legacy WindowsPowerShell and
missing/mixed-case PATH references, and native COM shortcut target/icon checks
across update and owned uninstall. Registry tests still use isolated keys only.

The PowerShell consumer's offline validation and task-owned installer delivery
passed. Its rebuilt standalone executable displayed the actual Cursive form in a
native terminal with Latest stable, system PATH and Start Menu controls. The
locked PATH opt-out remained unchecked; explicit cancellation returned 130 and
created no installation. A separate disposable PowerShell 7.7.0 installation
created PowerShell.lnk beneath an explicit temporary Start Menu directory.
Windows COM verified both its target and embedded icon location use current;
the actual PowerShell icon resource was inspected. Persistent PATH writes were
disabled throughout acceptance.
Repeat installation reused the verified payload and kept one build. Retained
uninstall removed the disposable shortcut, junction and executables, preserving
configuration. Both persistent user and system PATH strings and registry types
were unchanged against the follow-up baseline. Live UAC/system PATH writes and
native other-platform checks remain unexecuted.
