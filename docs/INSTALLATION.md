# Installer configuration and ownership

Doinstall's builder accepts resolved application metadata, payload location, and
nested `runtime` settings, plus optional producer-only `packaging` names.
Producer tasks, gathers, application payload creation, and version
policy are responsibilities of the chosen build system, not the destination
installer. Doinstall does not parse dotask settings or task files. It can launch
pinned included tools through [runtime lifecycle actions](INCLUDED-TOOLS.md).

## Install doinstall tools

For prebuilt tools, use a pinned [GitHub release](RELEASES.md). People can run
the platform's `doinstall-v<version>-<platform>-x64-setup[.exe]`; CI can verify and
extract `doinstall-v<version>-<platform>-x64-tools.zip` (Windows) or `-tools.tar.gz`
(Linux). The release contract documents checksums, metadata, licenses, exact
archive layout and the Ubuntu 22.04 / glibc 2.35 Linux baseline. Keep all four
native tools adjacent after extraction; the builder's query below then works
without installation or persistent PATH changes. First publication is pending.

From the source checkout, doinstall packages itself using its own builder,
runtime, and ZIP launcher:

```powershell
.\build.cmd package
```

The command builds native release tools and creates one self-extracting installer
under `artifacts/installers/<os>-<architecture>/doinstall-<build>/`. It prints the
actual runnable file path. The default application version comes from the root
Cargo package; `package --version VERSION` sets an explicit application version,
and `--output-parent DIRECTORY` changes the output parent. Existing differing
builds are refused, not overwritten. Packaging never launches installation.
`--result-file FILE` writes JSON `FilePath` outside installer output for automation.
Release assembly additionally uses `--distribution-dir DIR` for notices/metadata
and checks that its tool snapshot matches the current build.
The source recipe is [packaging/doinstall.yaml](../packaging/doinstall.yaml).
End users running the resulting file need no Rust SDK or archiver.

Run that printed installer and accept or customize its normal interactive form.
On Windows the default install root is `%LOCALAPPDATA%\Programs\doinstall`, with
additional commands enabled in its parent `%LOCALAPPDATA%\Programs`. The commands
are `doinstall`, `doinstall-builder`, and `doinstall-server`; the unassembled
`doinstall-launcher` stays alongside the real builder as template data. All four
binaries and their license live in the active immutable build. The normal PATH
policy recognizes an existing PATH directory and otherwise offers to add it.
Open a new terminal after changing PATH. Unix defaults are `~/.local/lib/doinstall`
and `~/.local/bin`; shell PATH setup remains explicit on Unix.

The installed builder reports its actual sibling runtime/template paths:

```powershell
doinstall-builder --print-tool-paths
$tools = doinstall-builder --print-tool-paths | ConvertFrom-Json
```

This read-only query returns JSON `Installer` and `LauncherTemplate` absolute
paths, validated as native host tools. It resolves beside the real builder
process, even when invoked through a command shim. Use these values when a build
system needs native executable bytes; do not package a PATH shim. The query must
be used alone. No registry scanning, receipt parsing, version-directory search,
compatibility lookup, or build-system configuration is involved.
Dotask's updated shared creator uses this query when tool paths are unspecified,
so an installed builder on PATH needs no per-project tool-path settings.

Upgrade by running another doinstall self-installer. Retained management files
and immutable versions follow the same normal ownership contract. Manually copied
tools in an unrecognized existing directory are refused; the installer does not
adopt or migrate them. To uninstall on Windows:

```powershell
& "$env:LOCALAPPDATA\Programs\doinstall\installer\installer.exe" uninstall
```

Use the chosen root if customized; Unix uses `<root>/installer/installer`.
Extraction sources remain intentionally retained. Local release acceptance
covered Windows x64 and Ubuntu 22.04.5 x64 in Docker, including self-hosted
install/discovery/repackage/uninstall. Hosted Actions execution remains pending;
macOS/ARM64 release testing is deferred. See [release acceptance](RELEASES.md#local-verification-and-acceptance).

## Assemble an application installer

Run the build-machine tool with explicit installer, config, and output paths:

```sh
doinstall-builder --installer /tools/doinstall --config installer.yaml --output /delivery/example-1.0
```

Windows tools use `.exe`. Builder paths resolve from its working directory; the
payload resolves from the configuration file. Explicit `--output` directories
must be fresh; keep the builder out of the resulting distribution. Distribute the
complete installer directory. Run the packaged executable with
`--non-interactive --install-dir ABSOLUTE_PATH` for unattended
installation, supplying the YAML's required inputs. The default installer name
is `<id>-setup-v<version>[.exe]`, with matching `<id>-setup-v<version>.yaml`.
Interactive behavior and shortcuts are controlled by `runtime`.

## Packaging names

The source YAML may include builder-only settings:

```yaml
packaging:
  installer-name: dotask-setup-v1.23.2610.1413.exe
  launcher-name: dotask-setup-v1.23.2610.1413-se.exe
```

These are literal portable filenames, not paths or version templates. Unknown
settings, reserved names, collisions, and Windows names without `.exe` fail.
The defaults derive from `application.id` and the resolved application version;
unsafe version bytes use the same percent encoding as build directory names.
Unix defaults omit `.exe`. The installer YAML name is derived automatically:
remove only a final `.exe` (case-insensitive), then append `.yaml`. Periods in
Unix versioned executable names remain intact. The runtime uses this exact name
beside its executable; `--config FILE` is the only override, with no alternative
name search or fallback.

The builder removes `packaging` from distributed YAML. The destination runtime
does not accept producer settings. Installed management files retain their
internal `installer[.exe]` and `installer.yaml` names, independent of delivery
names, so receipts, recovery, and uninstall keep their ownership contract.
There are no compatibility loaders, conversions, or migrations.

## Self-extracting launchers

### Build-machine recipe for people and AI assistants

1. Obtain `doinstall-builder[.exe]` for the build machine, and matching
   `doinstall[.exe]` / `doinstall-launcher[.exe]` tools for the destination OS and
   architecture, from the same doinstall build. The launcher is a template, not
   a generic ZIP extractor. Do not substitute a command shim for either target
   executable. Prebuilt tools need no Rust SDK; building these tools from source
   is a separate developer step (`build --stage-dir PATH`).
2. Build/publish the application into a payload directory. Write resolved YAML
   with application identity/version, target platform/architecture, payload path,
   and runtime settings. The native builder does not run build steps. For example,
   save this as `installer.yaml` beside a `published/` directory containing
   `example.exe`:

   ```yaml
   schema: 1
   application: {id: example, name: Example App, version: 1.2.0}
   platform: windows
   architecture: x64
   payload: ./published
   runtime:
     interactive: true
     commands:
       - {name: example, executable: example.exe}
     defaults:
       windows: {add-to-path: false}
   ```

3. Create the result file's parent, then run the builder. From that project
   directory in PowerShell, with tools under `C:/Tools/doinstall`:

   ```powershell
   New-Item -ItemType Directory -Force ./artifacts | Out-Null
   & C:/Tools/doinstall/doinstall-builder.exe --installer C:/Tools/doinstall/doinstall.exe --launcher-template C:/Tools/doinstall/doinstall-launcher.exe --config ./installer.yaml --output ./artifacts/example-1.2.0 --self-extracting --result-file ./artifacts/example-result.json
   $launcher = (Get-Content ./artifacts/example-result.json -Raw | ConvertFrom-Json).FilePath
   & $launcher --extract-to ./artifacts/validation-source -- --validate
   ```

   The output directory must be fresh. Use the returned `FilePath`; do not
   reconstruct it from names. The result file must remain outside the package.
   Validation extracts and retains sources but does not install the application.
   On Linux/macOS use host/target tools without `.exe`, appropriate YAML target
   values, and executable payload names. The full builder invocation is below.
4. Distribute only `artifacts/example-1.2.0/example-setup-v1.2.0-se.exe`.
   Running it opens the installer in the same console. For automation, pass
   `--non-interactive` and explicit temporary installation/command roots when
   testing. Use `--extract-to PATH` for a chosen new/empty extraction directory;
   extracted sources remain after the installer exits. See the details below
   for signing, cross-platform packaging, and retained sources.

Set optional literal delivery filenames under `packaging` in the source YAML;
the builder derives the matching installer YAML name automatically. Keep
application build steps and dotask settings outside native resolved YAML.
If using dotask, its separately installed shared adapters and source build-step
contract are documented in
[dotask's installer guide](https://github.com/kodybrown/dotask/blob/develop/docs/INSTALLATION.md#self-extracting-build-and-gather-workflow).

### Container, extraction, and process contract

```sh
doinstall-builder --installer /tools/doinstall --config installer.yaml --output /delivery/example-1.0 --self-extracting --launcher-template /tools/doinstall-launcher --result-file /delivery/result.json
```

Windows tools use `.exe`. `--output` remains a fresh output **directory**;
self-extracting mode publishes only the completed launcher inside it. Directory
mode publishes the installer, matching YAML, and payload. `--output-parent`
derives a directory from build metadata and reuses only matching verified
contents. `--result-file` reports the absolute runnable artifact in either mode.
Do not distribute the builder or the unassembled launcher template.

The builder and launcher template are ordinary compiled Rust tools. Consumers
need no Rust SDK, shell packaging script, or installed ZIP utility to assemble
or execute a package. Supply the installer and launcher template for the
package's target platform/architecture. The builder's host can differ from the
target; it validates target binaries without executing them. Native builders
can be built for Windows, Linux, and macOS, x64 and ARM64. Windows distribution
tools should be built with the repository launcher to use the static CRT.

The container is a precompiled native executable followed by a Deflate ZIP,
strict schema-1 JSON manifest, and versioned footer. Unsupported formats fail
directly. SHA-256 checks detect archive/file corruption; they are not publisher
authentication. Extraction refuses traversal, links, aliases, duplicate entries,
unknown files, and file/directory collisions before starting the installer.
Target Unix executable permissions are carried in the archive.

```sh
./example-setup-v1.0-se --extract-to /chosen/new-directory -- --non-interactive
```

`--extract-to PATH` selects the exact extraction directory, relative to the
caller's working directory when not absolute. It must be new or empty and must
not traverse links/junctions. Without it, each execution creates a fresh
directory under the OS temporary root, prefixed with the launcher's filename
stem and a random suffix. System temporary-root aliases are resolved before
creating that directory. The launcher prints its source directory to stderr.
All extracted files are intentionally retained after success, failure, or
cancellation, including incomplete extraction on failure. There is no cleanup
or sweep of earlier runs. OS temporary cleanup is not guaranteed; use an
explicit persistent path for long-term retention. Rerun the extracted installer
directly to reuse that source directory; a new launcher run extracts afresh.

`--launcher-help` describes extraction without extracting anything. Other
arguments are passed to the installer; `--` ends launcher option parsing. Both
processes use the same console. The launcher inherits standard handles,
environment, and working directory, with no I/O capture or forwarding. Windows
waits quietly and returns the installer status, keeping itself alive during
Ctrl+C cancellation so the installer can restore the terminal. Linux/macOS use
`exec` to replace the launcher with the installer. No new terminal is opened.
Existing terminal requirements for interactive mode still apply.

Sign the completed launcher after packaging, not the input template. Input
template signatures are removed because they cover only the original bytes.
The footer reader accounts for PE certificate and Mach-O signature trailers.
For Mach-O, assembly removes the old `LC_CODE_SIGNATURE` load command as well
as its blob; an empty command is not an unsigned executable to Apple's signer.
Code/data offsets stay fixed. The appended container extends `__LINKEDIT` and its
trailing string-table range as unreferenced bytes, preserving existing symbol
offsets and preventing the signing allocator from discarding the payload. This
requires the original string table to end at the unsigned template boundary,
apart from up to 15 alignment bytes; unsupported layouts fail before signing.
See Apple's [signature reader](https://github.com/apple-oss-distributions/Security/blob/main/OSX/libsecurity_codesigning/lib/machorep.cpp)
and [link-edit checks](https://github.com/apple-oss-distributions/cctools/blob/main/libstuff/checkout.c).
Native macOS packaging uses the OS-provided `codesign` for ad-hoc signing and
then runs `codesign --verify --strict` on the result. When packaging a macOS target
on another OS, sign the final file on macOS before running it
(`codesign --force --sign - FILE`); trusted
distribution signing/notarization remains the producer's responsibility.
When copying a Unix launcher from Windows, set its executable bit on Unix.

## Installer YAML schema 1

This example packages an already-built Windows application. Use `linux` or `macos`
and appropriate executable paths on those systems. Architectures are `x64` and
`arm64`. Paths inside the payload use `/` and must not escape the payload.

```yaml
schema: 1
application:
  id: example
  name: Example App
  version: 1.2.0
  build:
    stamp: 26279-0612       # UTC YYDDD-HHMM; supplied by the application build
    commit: abcdef71234567890123456789012345678901234  # optional
    dirty: false
  author: Example Author
  copyright: Copyright (C) 2026 Example Author
  description: A desktop application.
platform: windows
architecture: x64
payload: ./published
runtime:
  theme: default           # optional; currently the only supported theme
  interactive: true
  confirm-cancel: true      # dialog cancellation confirmation; defaults to true
  register-with-windows: true  # optional per-user Programs and Features entry
  commands:
    - name: example
      executable: example.exe
  shortcuts:
    - name: '${shortcut-name}'
      executable: example.exe
      arguments: []
      terminal: false
      desktop: true
      start-menu: true
      local: true
  inputs:
    channel:
      type: choice
      choices: [stable, preview]
      required: true
      default: stable
      prompt: Choose a channel
      group-index: 3       # optional visual group; does not affect value resolution
  defaults:
    common:
      additional-command: false
      confirm-install: true
      desktop-shortcuts: false
      local-shortcuts: true
    windows:
      add-to-path: true
      start-menu-shortcuts: true
      start-menu-nested: false
      shortcut-name: Example App
  profiles:
    omarchy:
      values:
        desktop-shortcuts: false
  values: {}
  settings:
    - '${local-app-data}/Example/settings'
```

The runtime finds matching-name YAML beside itself, independent of working directory
(only `.exe` is stripped before appending `.yaml`).
`--config FILE` overrides that path. Payload paths resolve relative to the YAML;
packaging rewrites the payload reference to its packaged directory or ZIP.
ZIP traversal, duplicate paths, and links are rejected. Links inside directory
payloads are also rejected. Executable permissions are preserved on Unix.
`installer.yaml` and `installation.yaml` are reserved at each payload's root.

Inputs support `string`, `path`, `boolean`, and `choice`, with `required`, `prompt`,
`default`, and `choices`. Optional `group-index` is a nonnegative integer for
interactive presentation only. Equal indices appear together, groups sort in
ascending order, and controls retain their existing order within each group.
Built-in defaults are 0 (installation location), 1 (command options), and 2 (shortcuts).
Application inputs default to 3. Groups are separated by blank spacing without
generated headings. An application input can join a built-in group by using its
index. Grouping never changes input precedence, validation, dependencies, or the
order of plain-mode prompts. Values are resolved in this order, highest first:

1. CLI overrides (`--set NAME=VALUE`).
2. Explicit YAML `values`.
3. Selected profile `values`.
4. OS `defaults`.
5. `defaults.common`, input defaults, then built-in location defaults.

Profiles are selected by `--profile NAME`, or optional `detect` strings matching
`XDG_CURRENT_DESKTOP` components. Multiple matches fail and require an explicit
profile. Omarchy can be selected explicitly; distribution detection is not inferred
from a desktop identifier. Unknown fields/inputs and invalid types/choices fail.
Templates support `${home}`, `${local-app-data}`, `${config-home}`, `${app-data}`, and named inputs.
`${app-data}` uses `%APPDATA%` (Roaming) on Windows and absolute `$XDG_CONFIG_HOME`
on Unix, falling back to `<home>/AppData/Roaming` and `<home>/.config`, respectively.
Empty or relative environment paths use the fallback. `${config-home}` keeps its
existing XDG behavior on every platform, including Windows.
Unresolved references fail. Built-in path inputs must resolve to absolute paths.

Custom `string` inputs may specify `expand: false` to retain literal application
templates such as `${HOST}-${date:yyyyMMdd}.txt`. This applies to defaults, CLI
overrides, plain prompts, and the dialog. Other inputs continue expanding by
default; built-in inputs cannot disable expansion. Literal values should be
copied through settings-file `set` mappings, not interpolated into installer
paths or lifecycle command templates.

### Initialize editable settings

Use `runtime.settings-files` to create YAML, JSON, or plain-text application settings outside
the immutable application builds, in interactive or unattended installation.
This is an installer-native operation; it requires no bundled task runner, script,
or application-specific installer code.

```yaml
runtime:
  inputs:
    backup-folder:
      type: path
      default: '${home}/Backups'
      prompt: Backup folder
    backup-name:
      type: string
      expand: false
      default: '${HOST}-${date:yyyyMMdd}.txt'
      prompt: Backup filename template
  settings-files:
    - source: defaults/settings.yaml
      destination: '${config-home}/example/settings.yaml'
      format: yaml
      if-exists: preserve
      set:
        /entries/0/destination: backup-folder
        /entries/0/filename: backup-name
```

`source` is a regular file relative to the payload. `destination` expands
installer inputs and must be an absolute file path outside application, command,
payload, shortcut, explicitly declared settings, and lifecycle-managed locations.
Duplicate/overlapping destinations, links, junctions, and directory destinations
are rejected. `format` is `yaml`, `json`, or `text`; `if-exists: preserve` is required and
is the only supported policy.

For `format: text`, the source is copied byte-for-byte without decoding, parsing,
or template expansion. This supports INI and application-specific `.settings`
files, preserving encoding, BOM, comments, and line endings. `set` must be omitted
or empty for text. For example:

```yaml
runtime:
  settings-files:
    - source: defaults/example.settings
      destination: '${app-data}/example/example.settings'
      format: text
      if-exists: preserve
```

For YAML/JSON, each `set` key is an existing RFC 6901 JSON pointer identifying a scalar in the
defaults document, including array indices. Its value is an input name. Resolved
input values are copied with their types preserved; scalar-type changes, missing
inputs, and missing/malformed pointers are errors. Values are serialized safely,
without interpreting application-owned `${...}` tokens. With an empty/omitted
`set`, the validated defaults are copied byte-for-byte, preserving comments,
UTF-8 BOM, and line endings. With overrides, a new document is serialized; existing
user files are never parsed or reformatted.

All sources and requested changes are validated before installation writes.
`--validate` checks them without creating settings or parent directories. Actual
initialization uses an exclusive atomic publication, so an existing or concurrently
created regular file is preserved byte-for-byte. Changes to inputs or bundled
defaults on upgrade do not overwrite an existing settings file.

Only files actually created by this installation are added to its settings
inventory. Existing unowned files are preserved without adoption and remain
untouched even by `--remove-settings`. Newly created settings are preserved by
default on uninstall and may be removed by that explicit option. Other application
documents/backups must not be declared as settings. Destination locks coordinate
different application installations, and recorded ownership survives pending
activation retries. If a process terminates between creation and recording
ownership, the file is conservatively preserved as unowned on retry.

## Windows app registration

To list an application in **Programs and Features** (`appwiz.cpl`) and
**Settings → Apps → Installed apps** for the current user, add this field to
the existing `runtime` mapping in `installer.yaml`.

```yaml
runtime:
  register-with-windows: true
```

The default is `false`. This is a developer decision for the package. The
installer has no registration prompt, checkbox, CLI switch, or `--set` input.
Registration works with interactive and unattended installation. It requires
a Windows target that supports ordinary uninstall. Lifecycle-managed packages
cannot enable it. Packaging and `--validate` leave the registry untouched.

The listing uses `application.name`, `application.version`, and
`application.author` (publisher), plus the resolved installation directory.
The first declared shortcut supplies its icon or executable, even if the user
skips shortcut creation. Without shortcuts, the first command supplies its
executable. The icon follows the active build through `current`.
Windows **Uninstall** runs the retained `installer\installer.exe` with
`uninstall --interactive`. The quiet uninstall command preserves settings.

DoInstall creates one key per application ID and installation directory under
`HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall`. Run updates and
uninstall as the installing user. Reinstalling refreshes the same entry or
recreates a missing one. An update that omits the option or sets it to `false`
removes the owned entry, as does uninstall. The receipt records a hash of the
registry values. An unowned key or unexpected change blocks replacement and
removal before application files are changed.

## Online GitHub ZIP sources (Windows x64)

Schema 1 also accepts a `source` instead of a local `payload`. An authored online
recipe omits `application.version` because the GitHub release tag supplies it.
Policy blocks use strict field/type validation. Interactive online installers use the same themed
setup form as bundled installers, with release resolution/download progress and
modal MSI/manual-selection confirmations. `--plain` selects line prompts;
`--non-interactive` remains unattended. The form shows the selected PATH scope
and directory, offers an independent PATH checkbox, and honors an explicit
`--set add-to-path=false` as a locked opt-out.

```yaml
source:
  kind: github-release
  repository: owner/application
  release: latest-stable
  version: {from: tag, strip-prefix: v}
  asset: 'Application-${version}-win-${architecture}.zip'
  archive: zip
  checksum:
    algorithm: sha256
    from: asset-digest
    fallback: {asset: hashes.sha256, format: sha256sum}
```

The exact ordinary ZIP asset is selected from GitHub's latest-release API;
draft/prerelease responses, missing/ambiguous assets, malformed hashes, checksum
mismatches, and unexpected download origins fail. No credentials are required;
GitHub rate limits and network failures remain errors. HTTPS verification is
enabled. Metadata is bounded to 8 MiB, downloads to 1 GiB, ZIPs to 100,000 entries
and 8 GiB expanded data. Existing ZIP path/link/collision checks still apply.

Resolve once per attempt and record `resolved-source` (release/asset IDs, tag,
version, original URL, SHA-256) in each installed snapshot. A pending activation
pins recovery to that artifact even if GitHub's latest release changes. An exact,
unmodified installed payload can be reused. Numeric release versions cannot
silently downgrade the recorded active version. Application build identity still
includes its configuration and payload inventory. Online recipes do not supply
packaging timestamps or an application build stamp.

`--validate` validates the online recipe offline; it does not claim that upstream
assets are available or executable. The runtime also accepts producer-only
`packaging` filename preferences when reading an authored recipe; these contain
no destination actions and are omitted from installed snapshots. `build-steps`
remain unsupported by the runtime.

## Managed current links and validation

Every installation creates `current` in the application root by default.
Windows uses a directory junction. Linux and macOS use a symbolic link.
The link selects the build activated by the last successful install, including
when you deliberately reinstall an older version. DoInstall never chooses a
build by sorting the contents of `app/`.

No additional YAML is required for this layout. The optional Windows x64
`runtime.activation` block below makes the policy explicit and can specify
a different link name. An update must keep the recorded name. Reserve that
name for the link when choosing command names.

When updating a recognized installation with direct launchers, DoInstall
creates the link if its location is unused and updates the owned launchers.
A manually created link or an edited shim blocks the update. DoInstall
does not adopt either, even if the target is the active build.

```yaml
runtime:
  activation:
    kind: current
    name: current
    link: junction
    on-manual-change: prompt
  validation:
    required-files: [application.exe]
    executable: application.exe
    arguments: [--version]
    expected-stdout: 'Application ${version}'
    timeout-seconds: 15
    environment: {}
  preserve-files: [application.json]
```

If `validation` is configured, DoInstall checks the payload before destination
writes and repeats the check through the activated link.
DoInstall runs the specified executable directly, preserves argument boundaries,
closes stdin and contains process descendants. Set a timeout of 1..120 seconds.
Trimmed UTF-8 stdout must match exactly. Output above 64 KiB is rejected.
`${version}` is the resolved application version.

DoInstall records link ownership in the installation receipt. Unix switches
the symlink with one rename. Windows moves the prior junction aside before
putting the new one in place. If validation fails, DoInstall restores the
previous selection. A journal allows retry after interruption.
Files, ordinary directories, foreign targets, and unknown builds
are refused. Manual selection of another validated owned build prompts before
replacement and is refused unattended. On Windows close processes using the
managed root before switching. DoInstall never terminates existing applications.
Retain versions by leaving `prune-old-versions` false. General data/schema rollback
compatibility is not implied by changing an executable selection.

`preserve-files` is an explicit list of relative configuration/profile filenames,
not patterns or directories. Executable entry points and installer metadata are
ineligible. These files are deliberately mutable exceptions to build integrity;
their names are recorded in the build receipt. Existing files are copied from the
previously selected build into a newly staged build, and retained on pruning or
uninstall. Other unrecorded files retain the existing ownership protections.
Normal per-user application settings remain outside version directories.
If the first activation fails, unchanged bundled configuration defaults are
removed with the failed installation; configuration changed by the application
is retained and may require choosing a fresh root before retrying.

### Independent PATH scope and precedence

```yaml
runtime:
  path:
    scope: system
    directory: '${install-dir}/current'
    position: {before-command: application.exe, otherwise: append}
    elevation: when-needed
```

This Windows policy replaces `add-to-path`. Specifying both in configuration is an error.
The explicit CLI opt-out `--set add-to-path=false` disables all PATH writes for
disposable acceptance. `scope` is `user` or `system`, independent of installation
scope. The directory must expose this installation's managed junction. Remove
duplicates of that target and insert it before the first persistent PATH entry
providing the configured command, otherwise append it. The optional
`position.before-path-containing` also matches raw or expanded PATH entries,
ignoring case, whether or not the directory or command exists. For PowerShell,
use `before-path-containing: PowerShell` to precede WindowsPowerShell as well as
other PowerShell directories. The earliest command or text match wins. Preserve unrelated entries,
unexpanded references, and registry string types. Existing shells retain their
environment; Windows is notified after successful changes.

`${user-program-files}` is resolved through the Windows Known Folder API in the
original user's process. A system PATH change elevates only when necessary; the
helper validates receipt ownership and the selected target, writes only the
configured PATH policy, and never executes the downloaded application. Alternate
administrator credentials do not change the selected user installation directory.
A declined/failed PATH update leaves a validated installation with a distinct
failure diagnostic; rerunning retries setup. PATH entries remain on uninstall,
following the existing conservative cleanup policy.

### Existing MSI installations

`runtime.preflight.installed-applications` accepts Windows Installer checks with
`kind: windows-installer`, `match: {display-name-prefix: ..., publisher: ...}`,
and `action: offer-keep-or-manual-uninstall`. The installer enumerates native
uninstall registrations without launching PowerShell or querying Win32_Product.
Matching MSI products are identified with manual Windows Settings instructions.
Interactive use confirms coexistence; unattended use keeps them with a warning.
No MSI uninstall or machine installation modification is performed.

### Windows Terminal profiles

Windows packages can declare an optional Terminal
profile. Keep its GUID stable across versions:

```yaml
runtime:
  windows-terminal:
    guid: '{3f7fefb3-6fe0-4ae3-9dfd-86c77f5ec1bb}'
    name: PowerShell (DoInstall)
    executable: pwsh.exe
    icon: ms-appx:///ProfileIcons/pwsh.png
  defaults:
    common:
      windows-terminal-profile: true
      windows-terminal-default: false
```

The form and plain prompts offer separate registration and default-profile
choices. Making a profile the default requires registration; the form disables
and clears that choice when registration is unchecked. Unchecking an option
skips that action and preserves previously configured integration.

Registration writes one receipt-owned UTF-8 JSON fragment under the current
user's native Local AppData `Microsoft/Windows Terminal/Fragments/DoInstall/`,
named `<application-id>.json`. Its quoted command line follows `current`.
An icon can use a Terminal `ms-appx:///` resource or a payload-relative image.
Registration alone does not rewrite Terminal settings. Existing modified or
unowned fragments are refused. See Microsoft's [fragment contract](https://learn.microsoft.com/en-us/windows/terminal/json-fragment-extensions).

The separate default option edits only the top-level `defaultProfile` property
in an existing settings file. Discovery selects Stable, then Preview, then the
unpackaged distribution. If none exists, launch Terminal once before choosing
this option. Custom/portable locations can be supplied explicitly with
`--set windows-terminal-settings-file=ABSOLUTE_FILE`; override the fragment
directory with `--set windows-terminal-fragments-dir=ABSOLUTE_DIRECTORY`.
Portable Terminal's own fragment-discovery policy still applies.

JSONC comments, trailing commas, UTF-8 BOMs, newline style and unrelated settings
are preserved. Ambiguous duplicate defaults, invalid JSONC and concurrent edits
fail without replacing the settings document. Original settings are backed up
under `installer/windows-terminal-backup-<sha256>.jsonc`. Ownership and intended
edits are journaled before writes so retry can complete interrupted setup.
An integration error leaves the validated application installed with a separate
diagnostic. No downloaded application is elevated to edit Terminal settings.

Uninstall removes the unchanged owned fragment and backups. It restores each
previous default only when that settings file still selects the managed GUID;
later user default choices and unrelated settings remain. Modified owned files
block cleanup. Win+X and Windows' default terminal application setting are not
changed; `defaultProfile` is a separate [Terminal startup preference](https://learn.microsoft.com/en-us/windows/terminal/customize-settings/startup).

Disposable acceptance must either pass `--set windows-terminal-profile=false`
or explicitly redirect both Terminal paths to temporary fixtures. PATH and
shortcut overrides remain necessary independently.

### Packaging online installers and delivery

The builder packages the engine and unresolved recipe without downloading the
application. `--self-extracting` embeds them in the existing launcher format.
Repeated named packaging reuses an identical recipe/tool snapshot; different
snapshots get distinct content-derived names.

`doinstall-builder --distribution-dir DIRECTORY` delivers its complete package
inventory plus adjacent `README.md`, `LICENSE.md`, and `installer.yaml` when
present, and writes `SHA256SUMS`. Its result `FilePath` then identifies the
delivered executable. `.doinstall-delivery.json` records delivery ownership:
identical files are reusable, recorded unchanged files can be refreshed, modified
or unowned conflicting files are refused, and unrelated files remain. Delivery
never launches the installer. Consumer tasks select their project-relative
`artifacts/releases/<os>-<arch>/` destination and keep package staging external.

## Unattended and interactive execution

The installer is console-only. Install and uninstall default to prompting;
`interactive: false` in `installer.yaml` selects unattended execution.
`--interactive` and `--non-interactive` override that setting and are mutually
exclusive. Interactive execution requires a terminal; redirected execution fails
with guidance to use `--non-interactive`, rather than silently installing.
Package creation, help, and `--validate` never prompt. Missing required values,
invalid configuration, and ownership conflicts stop with a diagnostic and nonzero
exit code. Interactive answers replace defaults; CLI-supplied inputs are read-only
in the dialog and skip their individual plain-mode prompts. Automation does not
require a second confirmation flag.

Interactive installation uses a themed Cursive form with three states:
installation choices, operation progress, and a summary with a Close button.
Uninstall uses the same flow, offering removal of declared settings unless a CLI
settings flag already supplies the policy. The title, copyright, and description
come from application metadata; the choices title also includes the version.
`runtime.theme` selects a theme by identifier, defaulting to `default`. Only this
internal theme is supported now. Custom `theme.yaml` files are deferred, and
unknown identifiers or file paths are rejected. The installer YAML cannot specify
individual colors, padding, dimensions, position, layout, or UI behavior settings.
The separate `confirm-cancel` runtime policy described below remains supported.
Default theme selection and omitted group indices are omitted from serialized
packages, so unused presentation metadata does not change package snapshots.

The default theme uses a dark navy backdrop, flat slate header/footer, a darker
editor with cyan text when focused, a filled cyan primary action and a distinct
white focused button. There are no box-drawing borders or half-block shadows.
The header and footer stay fixed while the inner form or result section scrolls.
Oversized metadata can scroll separately inside its bounded header area, keeping
controls and actions available. Main screens fill the terminal viewport;
confirmation and validation overlays remain compact. The action group has two
columns of right padding, matching the form's horizontal inset. Minimum-size
notices remain available.

Buttons use padded labels without angle brackets. Checkbox focus covers the
whole row, including wrapped continuation lines; clicking the row toggles it.
Enabled labels remain white and disabled controls are muted. Captions, package
description/copyright and PATH explanations use subdued gray. Group indices
retain their ordering and blank spacing, without generated headings. The built-in
caption is `Install to:`; application-defined prompts remain authoritative.

Choices show `Tab: move  Space: toggle  Esc: cancel` on a separate backdrop row
below the footer, shortening the hints when needed. Windows places affirmative
buttons first; Linux/macOS places negative buttons first. Confirm focuses No on
every platform, and Tab/Shift+Tab cycles its two choices even at narrow sizes.

Tab/Shift+Tab moves between enabled controls; Space toggles checkboxes. CLI inputs
are shown read-only. Dependent fields are disabled until their option is enabled,
retaining their values. Invalid inputs keep the choices screen open with a
validation diagnostic. Choices, progress and summary fill the terminal viewport.
Controls align at the top with consistent horizontal padding; text fields stretch
across the usable width. Actions stay at the bottom, with choices hints on the
last terminal row. Confirmation and validation dialogs remain compact overlays.
Long input values soft-wrap without inserting newlines into their stored values.
Editors grow to
at most four rows, then scroll to keep the cursor visible. Enter does not add a
newline; Tab/Shift+Tab continues navigating controls. Unicode content and cursor
positions survive resizing. Configuration and result bodies scroll when
space is limited. When the viewport is too small, a resize message recommends
at least 50 columns by 14 rows and replaces the view without losing
field values. The notice uses explicit contrasting text on the backdrop, including
when only the width or only the height is too small. Resizing during work does
not suspend filesystem operations.
Progress names the current operation, with no spinner, bar, or percentage. Summary
paths and errors wrap, and Close restores the terminal and prints operation
messages in scrollback. Cancellation returns 130, errors return 1, success 0.

`--plain` selects the original line-oriented prompts and summaries. This mode
prints the application banner, Installation Settings, and Installation Summary
(or corresponding Uninstallation sections). Separators follow visible console
width, including Unicode widths and narrow windows; unavailable width information
falls back to 80 columns. Unattended output remains plain.

`runtime.confirm-cancel` is a boolean that defaults to true. In the interactive
install/uninstall dialog, Cancel, Escape, or Ctrl+C asks for confirmation before
canceling choices or requesting a stop during work. The popup title is `Confirm`.
No is the default button regardless of its platform-specific position;
Enter, No, or Escape in that confirmation resumes the dialog without losing
values. Set `confirm-cancel: false` to request cancellation immediately. Closing
a completed summary never asks for cancellation confirmation. If work finishes
while confirmation is open, its summary replaces that confirmation automatically.
This option does not introduce prompts in unattended execution or change the plain-mode UI
Ctrl+C behavior. It is a runtime policy, not a `values` input or CLI flag.

After confirmation, cancellation stops at the next safe pre-write checkpoint. Once destination changes begin, the operation finishes rather than
abandoning a partially owned installation; failures retain the existing recovery
records. A late cancellation is reported as a completed operation in the summary,
not as an undo or rollback. Plain-mode Ctrl+C retains immediate interruption and
its existing journal/retry behavior. During an included tool, plain cancellation
first stops the owned process tree and saves its workflow recovery state.

The install prompts ask for the complete application directory, an optional
additional command (default No), its directory when enabled, and on Windows
whether to add the selected command directory to the user PATH (default Yes).
The additional directory is derived from the chosen install directory's parent,
including interactive changes, unless YAML or `--bin-dir` supplies another path.
If no additional command is selected, the application directory is the PATH
candidate. A directory already on persistent user/system PATH produces an
informational message and skips the registry write (and the plain-mode PATH
question). In the form, its PATH checkbox is checked and disabled, with an
explanation that no PATH change is needed. This checkmark represents existing
membership, not a new request to modify PATH. Changing to a directory outside
PATH restores the previous choice unless a CLI override locks it. A CLI-locked
PATH option explains that restriction as well; the hello preview deliberately
uses `--set add-to-path=false` to prevent PATH writes.
The dialog's Install button confirms the selected settings. In plain
mode, a final location summary precedes confirmation; boolean answers accept Y/N,
yes/no, and true/false, and Enter accepts the shown default. Ctrl+C, end of input, or
declining plain-mode confirmation prints `Canceled` and exits 130. Cancellation
before confirmation creates no installation. Interrupted activation retains its
recovery journal.

```sh
./installer --non-interactive --install-dir /tmp/example/apps/example --bin-dir /tmp/example/bin
./installer --interactive
./installer --interactive --plain
./installer --non-interactive --set desktop-shortcuts=false --prune-old-versions
./installer --validate
./installer uninstall --install-dir /tmp/example/apps/example
```

Built-in inputs are `install-dir`, `bin-dir`, `desktop-dir`, `start-menu-dir`,
`desktop-shortcuts`, `start-menu-shortcuts`, `local-shortcuts`, and
`prune-old-versions`, plus `additional-command`, `add-to-path`, and
`confirm-install`, `shortcut-name`, and `start-menu-nested`. These defaults and their prompt labels can be overridden using
`defaults`, `values`, and `inputs` in installer YAML. `confirm-install` controls
the plain-mode confirmation default; the dialog always requires its action button.
Boolean flags enable the corresponding option; use
`--set NAME=false` to disable it. Shortcut and pruning defaults are false unless
YAML changes them. `--validate` checks package/configuration without installing.
Failures return 1, cancellation returns 130, and success returns 0. Detailed errors identify failed operations;
output can be captured by the invoking automation. There is no separate log-file
or dry-run installation-plan interface yet.

Build systems invoke the packaged executable with ordinary argument tokens:

```sh
./installer --non-interactive --set add-to-path=false --install-dir /tmp/example/apps/example
```

Specify one action and each input only once; contradictory actions and duplicate
input overrides fail. Options requiring a value reject a following `--option`
as a missing value. Use `--set NAME=VALUE` for input strings beginning with `--`.

## Locations, launchers, and version retention

### Package and installed build names

Versions belong to the application being packaged, never the installer engine
or the build tool running the builder. `application.version` is an arbitrary
nonempty version string: SemVer, calendar versions, and custom labels are
supported. Common filename-safe characters, including SemVer `+` metadata, stay
readable; unsafe characters and literal percent signs are percent-encoded only
in directory names. The original version remains in metadata and display output.
Encoded version/build components must fit the filesystem-safe name limits.

Supply `application.build.stamp` as UTC `YYDDD-HHMM` to match the application's
embedded build information. Git `commit` is optional; when supplied it is stored
in full and displayed in names using its first seven characters. `dirty: true`
adds `-dirty` and requires a commit. When package creation has no build metadata,
the engine captures a packaging minute without a Git revision and saves it in
the package. Installation always uses that saved stamp. Direct installation of
an un-packaged config without build metadata retains a content-addressed identity.

`doinstall-builder --output-parent DIRECTORY` (with `--installer` and `--config`)
creates a directory named
`<app-id>-<app-version>-<stamp>[-<git7>][-dirty]`, with the engine, YAML, and payload
directly inside. The installed build under `app/` uses the same name without the
`<app-id>-` prefix. `--output DIRECTORY` remains an explicit complete package-path
override. `--result-file FILE` writes the absolute installer `FilePath` as JSON;
callers read that result instead of parsing console output. The result file's
parent must exist, and the file must be outside the completed package and must
not overlap the source config, installer executable, or payload. Invalid result
paths fail before package publication. A later I/O failure writing the report
leaves the completed package intact; the diagnostic returns failure.

Identical named packages can be reused. Matching names with different payload or
configuration are rejected without overwriting the package or installed build.
The internal full-content fingerprint remains an integrity check; no fingerprint
is appended to build-metadata-based names. Previously owned build directories
retain their names and receipts; no directory renaming or adoption is performed.

Default application roots are `%LOCALAPPDATA%/Programs/<id>` on Windows and
`~/.local/lib/<id>` on Linux/macOS. `--install-dir` selects the complete application
root, not its parent. A missing root or an existing, entirely empty ordinary
directory is accepted for a fresh installation. Any entry, including a hidden
file or an empty subdirectory, makes the root nonempty and requires a valid
ownership receipt. Inspection errors stop installation; link/junction protections
remain in effect. No existing contents are adopted or removed to make room.

A stable command is always created inside that root. An
additional command is optional (`additional-command: false` by default); its
suggested directory is the application root's parent. `BIN` is not consulted.
`--bin-dir` enables the additional command unless `--set additional-command=false`
explicitly disables it. Its location must be outside the application root;
an ancestor such as `%LOCALAPPDATA%/Programs` is permitted. Updates may enable,
disable, or move the additional command. The receipt's launcher inventory owns
the previous files independently of saved preference values. The installer locks
the previous and requested directories, verifies existing owned files, creates
the selected launchers, and removes only obsolete owned launchers. An unowned new
destination or modified old launcher stops the update before activation. A pending
activation must be retried with the same package and launcher destinations.

On Windows, `add-to-path` defaults to true and applies to the additional command
directory when enabled, or the application directory otherwise. The installer
appends only a missing directory to persistent **user** PATH, preserves existing
entries and the registry string type, and notifies Windows of the change. Existing
terminals keep their environment; reopen them to use the new command. Uninstall
removes only owned shims/sidecars and retains PATH entries, including shared parent
directories that may contain other applications' commands. Automatic PATH changes
are unavailable on Linux/macOS; add the selected directory to your shell's PATH.
DoInstall resolves explicit directory aliases before operating. It rejects
unexpected links and junctions inside managed paths.

```text
example/
  installer/
    installer.exe
    installer.yaml
    installation.yaml
  app/
    1.2.0-<build-id>/
      installer.yaml
      installation.yaml
      <application files>
  current -> app/1.2.0-<build-id>/
  example.exe
  example.shim
  Example App.lnk          # when local shortcuts are enabled
```

Root and additional commands both use `current`. For example, the Windows
shim reads `path = "C:\Apps\example\current\example.exe"` from its `.shim`
sidecar. A Unix command symlink targets `<install-dir>/current/example`.
Local and external shortcuts use the same stable path for their executable,
icon and working directory. An upgrade can leave identical launchers in place.
Use `current` in your own references if you want them to follow updates.
Paths that explicitly name a build remain pinned to that build.

Each build has a configuration snapshot and immutable inventory receipt. The
management receipt records actual locations, active/previous builds, launcher
ownership, settings locations, and hashes. Build identity includes payload files,
Unix permissions, and package configuration; timestamps are not identity.
Repeating an identical install does not change the previously active build.

`--prune-old-versions` prunes after successful activation, keeping the new active
build and the last active build. Modified or unsafe builds are retained with a
diagnostic. Older builds otherwise remain. Rollback and `--set-version` are deferred:
retention does not imply data/settings downgrade compatibility.

## Shortcuts

Console and GUI applications can both declare shortcuts. Each shortcut's
`desktop`, `start-menu`, and `local` booleans permit those locations; corresponding
input values select whether to create them. Requesting a location with no allowed
shortcut fails. Optional `icon` and `working-directory` are payload-relative.

Declare `name: '${shortcut-name}'` to offer a configurable shortcut name, which
defaults to `application.name`. Static names remain fixed; a package may declare
multiple distinct shortcuts. `--shortcut-name NAME` or `--set shortcut-name=NAME`
overrides the named input. Names omit the extension and may contain spaces or
Unicode. Empty/oversized names, control characters, path separators, invalid
Windows characters, reserved device names, and trailing dots/spaces are rejected.
An invalid interactive name reports the error and asks again. Template-expanded
names are validated before a shortcut is staged or installed.

On Windows, enabling a Start Menu shortcut prompts for its configurable name and
whether to nest it in a folder of the same name (default No). Set
`start-menu-nested: true` in Windows defaults, use `--start-menu-nested`, or pass
`--set start-menu-nested=true` to select `name/name.lnk`; otherwise the location
is `name.lnk`. The base defaults to the current user's Start Menu Programs folder.
Desktop/local shortcuts remain flat. Updates may rename shortcuts or change
their nesting; obsolete owned links are removed. Receipts record menu folders
created by the installer, which are removed only when empty. Preexisting folders
and folders containing unrelated files are preserved.

Linux application-menu `.desktop` entries remain flat. Windows nesting is rejected
on other platforms, since a desktop-file subdirectory does not itself define a
visible Linux submenu. Linux/macOS acceptance remains deferred. Doinstall's example
console package declares no shortcuts, so it offers no Start Menu question or
entry; the shortcut options are for applications packaged by this engine.

Windows uses native `.lnk` files and application entry points determine console
behavior. Linux uses `.desktop` files with `Terminal` metadata; desktop visibility
and trust still depend on the desktop environment. Defaults use `~/Desktop` and
`$XDG_DATA_HOME/applications` (falling back to `~/.local/share/applications`);
localized/custom desktop locations can use `desktop-dir`.
macOS GUI shortcuts are symlinks to app bundles through `current` and use the
bundle's launch defaults and icon. Custom arguments, working directories and
icons are rejected for GUI shortcuts. Terminal
shortcuts use `.command` files with explicit arguments and working directories.
macOS has no Start menu. Requesting it fails. Native macOS acceptance remains pending.

## Uninstall, settings, and ownership

Run the retained executable without rebuilding:

```sh
/path/to/example/installer/installer uninstall
/path/to/example/installer/installer uninstall --install-dir /path/to/example
```

On Windows, invoke `installer.exe`. Uninstall uses installed build snapshots and
ownership receipts; the original payload/package is unnecessary. Settings are
preserved by default. `--leave-settings` makes that explicit; `--remove-settings`
removes declared application-owned settings paths. They are mutually exclusive.
The runtime accepts `--remove-settings` and `--non-interactive`; otherwise
the retained installer's YAML controls prompt mode.
Application documents and unrelated files must never be declared as settings.
Settings remain in their ordinary locations, not linked into version directories.

Unowned destinations are never adopted. Modified owned launchers/builds block
uninstall before deletion; resolve the diagnostic rather than deleting receipts.
Unrecorded application files are preserved and reported. On Windows, close running
applications before uninstall; locked payloads fail preflight. The engine does not
force-close applications or manage services. A running Windows uninstaller may
move itself to a printed temporary directory, which can be deleted after it exits.

Operations are locked by installation and command directory. Activation keeps a
`pending.yaml` record for forward completion: retry an interrupted installation
with the same package and locations. Unknown modifications still fail. Uninstall
records progress for retry after partial removal. This is not user-requested
rollback, nor a guarantee that arbitrary failures restore the previous state.

Only the current YAML installation format is supported. There is no import,
migration, or backward compatibility with older installation formats. A directory
without a valid YAML receipt is never adopted, even if it contains dotask files.
Use a fresh installation root and unused command destinations, or manually remove
the previous installation and its launchers before using those locations again.
The new installer does not uninstall installations created by the previous engine.
Windows packages can enable [app registration](#windows-app-registration).
The retained uninstaller works independently of registration and Inno Setup.

## Optional terminal window presentation

Interactive Cursive install/uninstall dialogs attempt to set the host title to
`<application name> Setup` or `<application name> Uninstall`. These changes happen
after startup; no PowerShell, CMD, Bash or zsh wrapper is required. Terminal host
capabilities determine support, not the shell executable's name.

Runtime options (also forwarded by a self-extracting launcher):

| Option | Meaning |
| --- | --- |
| `--terminal-title TEXT` | Override the session title; control characters are removed and length is bounded. |
| `--terminal-icon FILE` | Request the first icon from an `.ico`, `.exe` or `.dll` for a classic Windows console. Relative paths use the current directory; unavailable resources are skipped. |
| `--terminal-size COLSxROWS` | Preferred minimum viewport, 50..500 columns by 14..200 rows. Never shrink a larger viewport; default preference is 80x24. |
| `--terminal-font-size PIXELS` | Opt-in classic Windows console font height, 6..72 pixels, retaining the current font family. Other hosts skip this option. |
| `--no-terminal-customization` | Keep the host's title, icon, dimensions and font unchanged. |

These preferences do not change installer inputs, YAML, settings files, package
identity or receipts. The console remains resizable and the person using it
controls its layout; a preferred viewport is not a fixed dialog size. Unsupported
operations are skipped silently and never prevent installation. Plain prompts,
unattended runs, package validation and redirected output emit no presentation
commands. No terminal is launched and no persistent profile/preferences are edited.

On Windows, title APIs can operate through ConPTY, though a host may suppress app
titles. Icon/font/viewport APIs are attempted only for a confirmed visible classic
Console Host window. Automatic 80x24 minimum sizing requires a dedicated console;
an explicit size preference also permits grow-only sizing in a reused console.
Icon selection is the explicit option, then an available declared shortcut icon
in a directory payload, then the installer's own executable resource. ZIP payload
icons unavailable before installation are skipped. This changes a console-window
icon, not the downloaded EXE's resources or a Windows Terminal profile/tab icon.
Windows Terminal retains host-controlled icon/font settings; recent versions can
accept live resize requests. IDE terminals retain host-controlled geometry.

Recognized VT terminals on Linux/macOS and Windows receive title requests.
Identified local Windows Terminal, iTerm2 and genuine xterm (XTERM_VERSION as well
as TERM) also receive grow-only viewport requests. Older versions or host policy
may ignore those requests; other terminals keep their current size. iTerm2
and xterm use the title stack for best-effort restoration. Local window operations
are skipped under SSH, tmux and screen; title requests may still pass through.
Unknown hosts receive no customization. TERM=xterm-256color alone never authorizes
window resizing, and inherited environment hints are not proof of visible support.

Captured classic-console state is restored where supported when the dialog
finishes; geometry/font/title/icon changes made manually during the session are
preserved where detectable. VT viewport size is restored only if it still matches the
requested size. Generic VT title restoration depends on the host/shell. No native
macOS, xterm, iTerm2 or Windows Terminal acceptance is implied by unit/render tests.

Example using an already assembled package in a supported classic Windows host:

```powershell
.\example-setup-v1.0.exe --terminal-size 100x30 --terminal-font-size 20
```

Resize protocol references: [Windows Terminal XTWINOPS support](https://github.com/microsoft/terminal/discussions/18593) and [iTerm2 session resize policy](https://iterm2.com/documentation/2.1/documentation-preferences.html).
