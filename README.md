<p align="center"><img src="docs/images/banner.svg" width="100%" alt="Pulse overview illustrated with example CPU, memory and GPU trends"></p>
<h1 align="center"><img src="docs/images/icon.svg" width="40" height="40" align="middle" alt=""> Rusty Pulse</h1>
<p align="center">See what is using your Windows PC now, then rewind to the moment it slowed down.</p>
<p align="center"><a href="#windows-downloads">Install</a> &middot; <a href="#find-a-slowdown">Find a slowdown</a> &middot; <a href="#what-the-numbers-mean">What the numbers mean</a> &middot; <a href="#shortcuts">Shortcuts</a> &middot; <a href="#privacy-and-local-data">Privacy</a> &middot; <a href="#build-from-source">Build</a> &middot; <a href="https://github.com/rusty-win-tools/Pulse/blob/main/docs/images/icon.ico?raw=true">Windows icon</a></p>

Pulse is a native Rust and GPUI performance monitor for Windows 11. Keep the
small floating monitor over a game or an editor, or open the dashboard to
compare processes, hardware, power and the last 24 hours of activity.

## Windows downloads

Choose the download that matches **Settings > System > About > System type**. No GitHub account is required.

| Your PC | Installer | Portable |
| --- | --- | --- |
| Intel or AMD (x64) | [Install x64](https://github.com/rusty-win-tools/Pulse/releases/latest/download/Pulse-windows-x64.msi) | [x64 ZIP](https://github.com/rusty-win-tools/Pulse/releases/latest/download/Pulse-windows-x64.zip) |
| Windows on Arm (ARM64) | [Install ARM64](https://github.com/rusty-win-tools/Pulse/releases/latest/download/Pulse-windows-arm64.msi) | [ARM64 ZIP](https://github.com/rusty-win-tools/Pulse/releases/latest/download/Pulse-windows-arm64.zip) |

- **Installer:** Close the app before updating. Run the MSI, then open **Rusty Pulse** from Start. It installs for your account only. Uninstall in **Settings > Apps** without removing your data or portable copies.
- **Portable:** Extract the ZIP to a folder and run `Pulse.exe`. No setup is required.

The [latest release](https://github.com/rusty-win-tools/Pulse/releases/latest) also includes standalone executables.
To verify an MSI, ZIP or EXE, open PowerShell in your download folder and run
`Get-FileHash .\Pulse-windows-x64.msi -Algorithm SHA256`, replacing the filename with yours.
Compare the hash with the entry for that filename in `SHA256SUMS.txt` from the same release.

Pulse requires a working DirectX graphics driver. It runs without administrator privileges or a background service.

## Find a slowdown

Start in **Overview** and click the resource that spiked. If the spike has
already passed, choose its timestamp in **History**. Check **App history**
before blaming a single busy sample: it shows which apps accumulated CPU
time or I/O over the day.

- **Overview** shows about two minutes of live readings, top CPU users,
  a logical-processor heat strip, and suggestions based on the current sample.
  Click a resource card to open the corresponding hardware page.
  Suggestions flag load, not a proven root cause.
- **Processes**: type to filter, press Backspace to edit or Escape to clear.
  Click a heading to sort, click it again to reverse, or freeze the list.
  **Group by app** combines matching executable names, ignoring case. Click
  a group to expand its individual PIDs in place. Memory sums working sets
  (shared pages may be counted twice); GPU shows the busiest individual engine
  reading in the group. Right-click an app to filter the list or open its
  history. Right-click a process to inspect it, copy its PID or path, open
  its folder, or request **End task** when available. Ending a task is
  immediate after confirmation and can discard unsaved changes. Descriptions
  are name-based hints, not verification of identity or publisher.
- **Details** offers sortable process columns for CPU, memory, I/O and GPU.
  **App history** compares CPU time, I/O totals and peak usage by executable.
  **Users** and **Services** link sessions and services to their processes.
- **History** records a snapshot about every 10 seconds while running. Review
  the last 24 hours by timestamp. Gaps mean the app or computer was inactive.
  Only the leading process per resource is recorded, not every process.
- **Startup** lists Run keys and Startup folders. Windows event 101 provides
  recent slow-start durations when available. Windows Settings manages startup.
- **Float monitor** opens a separate always-on-top monitor. Minimize the
  dashboard to keep it available. Close all Pulse windows to exit.

## Keep a running job awake

In **Processes** or **Details**, open an individual running process, check
its name and PID, then choose **Keep awake until exit**. You can also start
from **Power → Choose process**. This is off by default. Pulse asks Windows
to prevent idle system sleep, not to keep the screen on or change a power
plan. The active indicator opens **Power**, where **Turn off** releases the
request without affecting the job.

Pulse checks the process start time and waits on that process's Windows
handle, even if the list is frozen. The request ends when that process exits,
you turn it off, or the dashboard closes (including if a float monitor remains).
It never restarts automatically. Choose the actual worker, not a launcher:
Pulse doesn't follow children or detect completion inside a long-lived app.
Only one job can hold the request. Windows policy, manual sleep, the lid
switch and battery limits can still put the computer to sleep.

## Track AI usage locally

1. In **AI usage → Add subscription**, give the plan a unique local name,
   choose requests, tokens, credits or a USD budget, and enter its monthly
   allowance, fixed monthly fee (zero for a free plan) and reset day.
2. Open **Daily usage** to record one day's **total**, not a running balance.
   Click a recent day to correct it, or enter a past date. **Edit** changes
   the plan without removing records. Units are locked while records exist.
   **Clear all usage** and **Remove** require confirmation and affect only Pulse.
3. For multiple days or plans, choose **Import JSON** or drop one local
   UTF-8 `.json` file on the import panel. Review the affected plans, date
   ranges, replacement counts and totals before choosing **Apply import**.
   Example for plans named `Assistant` and `API budget`:

```json
[
  {"subscription": "Assistant", "date": "2026-04-07", "used": 24},
  {"subscription": "API budget", "date": "2026-04-07", "used": "2.15"}
]
```

Use these three fields only. Names match without regard to case. Use whole
nonnegative counts, or dollars with up to two decimal places for USD plans.
Imports replace matching days and leave all other days alone. Reimporting
does not double-count. Unknown names, duplicate plan/date pairs, future dates
or invalid entries reject the entire file. Limits: 32 subscriptions, 1 MiB
and 10,000 rows per import, 2 MiB local storage. Copy network or cloud-only
files to a local folder first.

Each cycle starts at local midnight on the reset day, clamped to the last
day of short months. Earlier days remain saved. **Spent** sums recorded
days in the current cycle. **Remaining** stops at zero and overages are
shown separately. Totals group like units and don't pool unused allowances.
No current-cycle entries means **N/A**, not zero. Check both the latest
usage date and save time: missing days can make spending look lower than it
is. Monthly fees are separate. Pulse never checks a provider account or
bill; don't enter credentials, prompts or keys.

## Compare Wi-Fi and PC load during a call

Open **Network → Wi-Fi & calls**. Choose the local adapter and a two- or
15-minute view. The three charts use the same sample order and percentage
scale. A drop means a fall of at least 15 percentage points between adjacent
readings, or a transition from a measured link to disconnected. Vertical marks
indicate CPU use of at least 85% or physical memory use of at least 90% in
that same sample. The latest eight drops show times and readings. These
coincidences don't explain the cause or measure call latency or packet loss.

Pulse uses the Windows WLAN real-time connection quality query (Windows 11
24H2 or later with driver support). It doesn't scan for nearby networks,
request network names, inspect calls or send test traffic. Missing or
unsupported readings aren't treated as zero. Sampling gaps over five seconds
break comparisons. The trend uses up to 450 readings per adapter in memory,
not the saved 24-hour history.

## What the numbers mean

- **CPU cores** switches between physical cores and logical processors when
  Windows supplies a complete mapping. Each tile shows current, average and
  peak use over 60 readings. Physical utilization averages sibling threads.
- **Memory** includes module inventory, available memory, cache, commit,
  kernel pools, faults, disk paging and the largest process working sets.
- **GPU** shows engine activity, dedicated and shared allocations across
  adapters, driver information and graphics memory capacity where available.
- **Storage** compares physical disks and mounted volumes. Select a disk for
  its throughput, queue, latency, partition layout and reported hardware
  details. Live volumes refresh every 15 seconds; partition and reliability
  data reflect the last hardware scan.
- **Network** separates download and upload, with traffic, packet and error
  counters per adapter. Use **Rescan** to refresh static device information.
- **Power** shows the Windows Settings power mode for the current source
  separately from the underlying Control Panel plan. Their names can differ.
  Windows Energy Meter and Power Meter readings and supported discrete Radeon
  driver sensors supply live watts. A CPU + GPU subtotal counts CPU packages
  and measured discrete boards (or chips if board readings are unavailable),
  not nested rails, peripherals, power supply losses or whole-system wall power.
  Zero or unavailable power counters show N/A. Energy in Wh is integrated
  over adjacent recorded samples in the last hour, skipping gaps. History
  details retain individual readings. Battery discharge appears when available.
  ACPI thermal zones are not necessarily CPU temperature sensors. Process
  and relative GPU percentages are not power measurements.

Disk activity is derived from physical disk idle time. Process I/O includes
non-disk traffic. Network totals include virtual adapters and can count traffic
more than once. GPU is the busiest Windows GPU engine across adapters.
Missing counters show N/A. No synthetic hardware readings are generated.
Hardware inventory and startup events are read locally via Windows PowerShell.
If these providers are restricted, live performance counters remain independent.

## Shortcuts

| Keys | Action |
| --- | --- |
| <kbd>Ctrl</kbd> + <kbd>B</kbd> | Switch between the full sidebar and the icon rail. |
| Type / <kbd>Backspace</kbd> | Filter a table or remove a character. |
| Arrow keys / <kbd>Enter</kbd> | Navigate process rows, expand a group or inspect a process. |
| <kbd>Shift</kbd> + <kbd>F10</kbd> or <kbd>Menu</kbd> | Open the selected process's menu. |
| <kbd>Ctrl</kbd> + <kbd>N</kbd> / <kbd>Ctrl</kbd> + <kbd>O</kbd> | In AI usage, add a subscription / preview a JSON file. |
| <kbd>Tab</kbd> / <kbd>Shift</kbd> + <kbd>Tab</kbd> | Move between AI form fields. Click or press <kbd>Ctrl</kbd> + <kbd>A</kbd> to select a field's text. |
| <kbd>Enter</kbd> / <kbd>Esc</kbd> | Save or cancel an AI entry. Import and deletion confirmations require a click. |
| <kbd>Esc</kbd> | Dismiss the active menu, close a detail view or clear the filter. |
| <kbd>Home</kbd> / <kbd>End</kbd> / <kbd>PgUp</kbd> / <kbd>PgDn</kbd> | Scroll the current view. |

## Privacy and local data

Pulse keeps history (including leading executable names), a theme preference
and a session lock under `%LOCALAPPDATA%\Pulse`. History is pruned at startup
and periodically while running. AI subscriptions and daily totals are stored
separately in `ai-usage.json` as plain local data until you remove them.
Pulse doesn't save import paths or power requests. To remove all stored data, close Pulse and
remove this folder. Pulse has no telemetry or cloud backend.

## WinUI 3 preview

The optional WinUI 3 interface uses a local Rust engine. It stores its own settings
and Worksets under `%LOCALAPPDATA%\Rusty\Pulse.WinUI`. The release downloads
still use the original interface; some features and shortcuts differ.

From the repository root, with the .NET 10 SDK, Windows App Runtime 2, stable Rust
for MSVC, Visual C++ tools and the Windows SDK:

```powershell
dotnet build .\winui\RustyPulse.csproj -c Release -r win-x64
cargo test --locked --release --manifest-path .\winui\engine\Cargo.toml
```

Open `RustyPulse.exe` in the build output. Keep `rusty-pulse-engine.exe` and
the other output files beside it. Press **Ctrl+Alt+J** for Worksets and help.

## Build from source

Install [stable Rust](https://rustup.rs) with rustfmt and Clippy, Visual Studio
C++ desktop tools for your architecture and the Windows SDK (including the
DirectX shader compiler). ARM64 builds also need LLVM/Clang on `PATH`.
From PowerShell in the repository:

```powershell
.\release.ps1
```

The script defaults to the PC's architecture. It checks formatting, runs
tests and Clippy, and verifies the executable's machine type and contents
of `dist\Pulse-windows-<arch>.zip`. Close Pulse before replacing `dist\Pulse.exe`.
For a cross-build, install the matching MSVC libraries and Rust target, then
pass `-Architecture arm64` or `-Architecture x64`. Cross-builds compile tests
without running them. [GitHub Actions](https://github.com/rusty-win-tools/Pulse/actions/workflows/windows.yml)
checks pull requests and `main` on both native architectures. After a PR merges
into `main`, a successful build publishes a versioned GitHub release and Actions
artifacts. [Microsoft Store packaging and submission](https://github.com/rusty-win-tools/Pulse/blob/main/store/README.md)
are paused.

The sampler lives in `src\monitor.rs`, Windows counters in `src\counters.rs`,
and the dashboard and design tokens in `src\ui`. `src\inventory.ps1` reads
hardware details using the Windows providers.

### Build the Windows installer

From the repository root in PowerShell 7.3 or later, with the .NET 8 SDK or newer:

```powershell
.\release.ps1 -Architecture x64
.\installer\build.ps1 -Architecture x64
```

Use `arm64` in both commands for Windows on Arm. The installer script restores WiX 5.0.2
in a temporary folder and checks the packaged executable against the ZIP before writing
the MSI to `dist`.
