<p align="center"><img src="docs/images/banner.svg" width="100%" alt="Pulse overview illustrated with example CPU, memory and GPU trends"></p>
<h1 align="center"><img src="docs/images/icon.svg" width="40" height="40" align="middle" alt=""> Rusty Pulse</h1>
<p align="center">
  <a href="https://github.com/rusty-win-tools/Pulse/actions/workflows/windows.yml"><img src="https://github.com/rusty-win-tools/Pulse/actions/workflows/windows.yml/badge.svg?branch=main" alt="Windows CI and release"></a>
  <a href="https://github.com/rusty-win-tools/Pulse/actions/workflows/security.yml"><img src="https://github.com/rusty-win-tools/Pulse/actions/workflows/security.yml/badge.svg?branch=main" alt="Repository security"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT license"></a>
</p>
<p align="center">See what is using your Windows PC now, then rewind to the moment it slowed down.</p>
<p align="center"><a href="#windows-downloads">Install</a> &middot; <a href="#find-a-slowdown">Find a slowdown</a> &middot; <a href="#what-the-numbers-mean">What the numbers mean</a> &middot; <a href="#shortcuts">Shortcuts</a> &middot; <a href="#privacy-and-local-data">Privacy</a> &middot; <a href="#build-from-source">Build</a> &middot; <a href="https://github.com/rusty-win-tools/Pulse/blob/main/docs/images/icon.ico?raw=true">Windows icon</a></p>

Pulse is a Windows 11 performance monitor with a native WinUI 3 dashboard
and a local Rust engine. Keep the
small floating monitor over a game or an editor, or open the dashboard to
compare processes, hardware, power and the last 24 hours of activity.

## Windows downloads

Choose the download that matches **Settings > System > About > System type**. No GitHub account is required.

| Your PC | Installer | Portable |
| --- | --- | --- |
| Intel or AMD (x64) | [Install x64](https://github.com/rusty-win-tools/Pulse/releases/latest/download/Pulse-windows-x64.msi) | [x64 ZIP](https://github.com/rusty-win-tools/Pulse/releases/latest/download/Pulse-windows-x64.zip) |
| Windows on Arm (ARM64) | [Install ARM64](https://github.com/rusty-win-tools/Pulse/releases/latest/download/Pulse-windows-arm64.msi) | [ARM64 ZIP](https://github.com/rusty-win-tools/Pulse/releases/latest/download/Pulse-windows-arm64.zip) |

- **Installer:** Choose **Exit Pulse** before updating. Run the MSI, then open **Rusty Pulse** from Start. It installs for your account only. Uninstall in **Settings > Apps** without removing your data or portable copies.
- **Portable:** Extract the **entire ZIP** to a new folder and run `Pulse.exe`. Keep the runtime, resources, subfolders and `rusty-pulse-engine.exe` alongside it.

Both formats include .NET and the Windows App SDK. `Pulse.exe` alone is not a portable copy.
To verify an MSI or ZIP, open PowerShell in your download folder and run
`Get-FileHash .\Pulse-windows-x64.msi -Algorithm SHA256`, replacing the filename with yours.
Compare the hash with the entry in [SHA256SUMS.txt](https://github.com/rusty-win-tools/Pulse/releases/latest/download/SHA256SUMS.txt) from the same release.

Pulse requires a working DirectX graphics driver. It runs without administrator privileges or a background service.

## Background monitoring

Open Pulse once to start monitoring. **Users**, **Services**, **Startup**,
**Inventory** and mounted local volumes load automatically. While monitoring,
sessions and services refresh about every 10 seconds, volumes every 15 seconds,
and startup and inventory every 10 minutes. **Refresh** requests an earlier update.

Closing the dashboard keeps Pulse running in the system tray by default.
Click the tray icon or open Pulse again to return. Right-click the icon and
choose **Exit Pulse** to stop monitoring and close all Pulse windows.
To exit when the last window closes instead, turn off **Settings → Keep
running when closed** in the sidebar. This setting does not start Pulse at
Windows sign-in. **Pause monitoring** stays in effect when the window is hidden.

## Find a slowdown

Start in **Overview** and click the resource that spiked. If the spike has
already passed, choose its timestamp in **History**. Check **App history**
before blaming a single busy sample: it shows which apps accumulated CPU
time or I/O over the day.

- **Overview** shows about two minutes of live readings, top processes ranked by CPU, memory, I/O or GPU,
  a logical-processor heat strip, and suggestions based on the current sample.
  Click a resource card to open the corresponding hardware page.
  Suggestions flag load, not a proven root cause.
- **Processes**: press **Ctrl+F** to filter and **Esc** to clear the filter.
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
- **History** records a snapshot about every 10 seconds while monitoring. Review
  up to 24 hours by timestamp. Choose **Save locally** to keep history between sessions.
  Only the leading process per resource is recorded, not every process.
- **Startup** lists Run keys and Startup folders. Windows event 101 provides
  recent slow-start durations when available. Windows Settings manages startup.
- **Float monitor** keeps CPU, memory, GPU, disk, download and upload graphs
  on top of other windows. Select **Show dashboard** to return.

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
2. Select **Record daily total** to record one day's **total**, not a running balance.
   Click a recent day to correct it, or enter a past date. **Edit plan** changes
   the plan without removing records. Units are locked while records exist.
   **Clear usage** and **Remove plan** require confirmation and affect only Pulse.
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

Open **Wi-Fi & calls**. Choose the local adapter and a two- or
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
- **Network** compares download and upload graphs across interfaces. Select an
  adapter for its history, traffic, packet and error counters. Use **Refresh hardware**
  to update static device information.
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
| <kbd>Ctrl</kbd> + <kbd>K</kbd> | Search pages, apps and process IDs. |
| <kbd>Ctrl</kbd> + <kbd>F</kbd> | Focus the current page's filter or open search. |
| <kbd>Alt</kbd> + <kbd>Left</kbd> | Go back from a detail view or to the previous page. |
| <kbd>Ctrl</kbd> + <kbd>B</kbd> | Switch between the full sidebar and the icon rail. |
| <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>J</kbd> | Open Worksets and the offline guide. |
| <kbd>Ctrl</kbd> + <kbd>1</kbd> through <kbd>9</kbd> | Jump to Overview, Processes, CPU cores, App history, History, Users, Wi-Fi & calls, AI usage or Details. |
| Arrow keys / <kbd>Enter</kbd> | Navigate process rows, expand a group or inspect a process. |
| <kbd>Shift</kbd> + <kbd>F10</kbd> or <kbd>Menu</kbd> | Open the selected process's menu. |
| <kbd>Ctrl</kbd> + <kbd>N</kbd> / <kbd>Ctrl</kbd> + <kbd>O</kbd> | In AI usage, add a subscription / preview a JSON file. |
| <kbd>Tab</kbd> / <kbd>Shift</kbd> + <kbd>Tab</kbd> | Move between AI form fields. Click or press <kbd>Ctrl</kbd> + <kbd>A</kbd> to select a field's text. |
| <kbd>Esc</kbd> | Dismiss the active menu, close a detail view or clear the filter. |
| <kbd>Home</kbd> / <kbd>End</kbd> / <kbd>PgUp</kbd> / <kbd>PgDn</kbd> | Scroll the current view. |

## Privacy and local data

Pulse keeps settings, Worksets (including any paths you attach) and AI usage
under `%LOCALAPPDATA%\Rusty\Pulse.WinUI`. It doesn't read or overwrite the
classic app's `%LOCALAPPDATA%\Pulse` profile.

History stays in memory by default. **History → Save locally** keeps up to
24 hours of readings, leading executable names and app usage on disk.
**Clear & turn off** removes that history without deleting subscriptions or
Worksets. Local files aren't encrypted. To remove all WinUI data, choose
**Exit Pulse** and remove the WinUI profile folder. Pulse has no telemetry or cloud backend.

## App updates

**App updates > Check for updates** compares this copy with the latest stable release on GitHub.
Turn on **Check automatically** for daily checks while the app is open and an in-app notice for each new version.
Checks are optional and off by default. They request only this app's public release address, never upload
your files or install anything. Check preferences and results are saved locally.

## Build from source

Install the [.NET 10 SDK](https://dotnet.microsoft.com/download/dotnet/10.0),
[stable Rust for MSVC](https://rustup.rs) with rustfmt and Clippy, Visual Studio
C++ desktop tools for your architecture and the Windows SDK.
From PowerShell 7.3 or later in the repository root:

```powershell
.\release.ps1
```

The script defaults to the PC's architecture. It checks the Rust engine with
rustfmt, tests and Clippy, then publishes `winui\RustyPulse.csproj`. It validates
the compiled XAML, native binaries, version and every file in
`dist\Pulse-windows-<arch>.zip`. Extract the ZIP to run the app.
For a cross-build, install the matching MSVC libraries and Rust target, then
pass `-Architecture arm64` or `-Architecture x64`. Cross-builds compile tests
without running them. [GitHub Actions](https://github.com/rusty-win-tools/Pulse/actions/workflows/windows.yml)
checks pull requests and `main` on both native architectures. A successful
build of the PR merge at the tip of `main` publishes both ZIPs, both installers
and `SHA256SUMS.txt`. [Microsoft Store packaging and submission](https://github.com/rusty-win-tools/Pulse/blob/main/store/README.md)
are paused.

The WinUI dashboard and shared controls live in `winui`. The Rust engine in
`winui\engine` reuses Windows providers from `src`. The root Cargo project
builds the classic interface, not the release app.

### Build the Windows installer

Build the matching ZIP first:

```powershell
.\release.ps1 -Architecture x64
.\installer\build.ps1 -Architecture x64
```

Use `arm64` in both commands for Windows on Arm. The installer script restores WiX 5.0.2
in a temporary folder and verifies the complete installed payload against the ZIP
before writing the MSI to `dist`.

## License

Rusty Pulse is available under the [MIT License](LICENSE).
Copyright (c) 2026 Rusty Pulse contributors.
