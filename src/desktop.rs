use crate::monitor::{Device, Shared, Task};
use std::{collections::BTreeMap, io, os::windows::process::CommandExt, process::Command, thread};
use windows_sys::Win32::{Foundation::*, System::Threading::*};
use winreg::{RegKey, enums::*};

#[derive(Default, Clone)]
pub struct FileInfo {
    pub company: String,
    pub description: String,
    pub version: String,
}

pub fn file_info(path: &str) -> FileInfo {
    use windows_sys::Win32::Storage::FileSystem::*;
    let mut info = FileInfo::default();
    if path.as_bytes().get(1..3) != Some(b":\\") || !path.as_bytes()[0].is_ascii_alphabetic() {
        return info;
    }
    let wide: Vec<_> = path.encode_utf16().chain([0]).collect();
    unsafe {
        let root = [wide[0], wide[1], wide[2], 0];
        if GetDriveTypeW(root.as_ptr()) != 3 {
            return info;
        }
        let size = GetFileVersionInfoSizeW(wide.as_ptr(), std::ptr::null_mut());
        if size == 0 || size > 4 * 1024 * 1024 {
            return info;
        }
        let mut bytes = vec![0u32; (size as usize).div_ceil(4)];
        if GetFileVersionInfoW(wide.as_ptr(), 0, size, bytes.as_mut_ptr().cast()) == 0 {
            return info;
        }
        let query = |name: &str| {
            let key: Vec<_> = name.encode_utf16().chain([0]).collect();
            let mut data = std::ptr::null_mut();
            let mut len = 0;
            (VerQueryValueW(bytes.as_ptr().cast(), key.as_ptr(), &mut data, &mut len) != 0
                && !data.is_null())
            .then_some((data.cast::<u16>(), len as usize))
        };
        if let Some((lang, n)) = query(r"\VarFileInfo\Translation")
            && n >= 4
        {
            let prefix = format!(r"\StringFileInfo\{:04x}{:04x}", *lang, *lang.add(1));
            let field = |key: &str| {
                query(&format!(r"{prefix}\{key}"))
                    .map(|(data, len)| {
                        String::from_utf16_lossy(std::slice::from_raw_parts(data, len))
                            .trim_end_matches('\0')
                            .trim()
                            .to_owned()
                    })
                    .unwrap_or_default()
            };
            info.company = field("CompanyName");
            info.description = field("FileDescription");
            info.version = field("FileVersion");
        }
    }
    info
}

#[derive(Clone)]
pub struct StartupItem {
    pub name: String,
    pub source: String,
    pub company: String,
    pub image: String,
    pub enabled: Option<bool>,
}

impl StartupItem {
    pub fn status(&self) -> &'static str {
        match self.enabled {
            Some(true) => "Enabled",
            Some(false) => "Disabled",
            None => "Unknown",
        }
    }

    pub fn matches(&self, query: &str) -> bool {
        query.is_empty()
            || [
                &self.name,
                &self.image,
                &self.company,
                &self.source,
                self.status(),
            ]
            .iter()
            .any(|s| s.to_lowercase().contains(query))
    }

    pub fn delay<'a>(&self, events: &'a [(String, String)]) -> Option<&'a str> {
        if self.image.is_empty() || self.source.ends_with("/ Package") {
            return None;
        }
        events
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(&self.image))
            .map(|(_, time)| time.as_str())
    }
}

fn image_path(command: &str) -> String {
    let command = command.trim();
    let path = if let Some(quoted) = command.strip_prefix('"') {
        quoted.split('"').next().unwrap_or_default()
    } else if let Some(end) = command.to_ascii_lowercase().find(".exe") {
        &command[..end + 4]
    } else {
        return String::new();
    };
    if let Some((var, rest)) = path.strip_prefix('%').and_then(|p| p.split_once('%'))
        && [
            "ProgramFiles",
            "SystemRoot",
            "windir",
            "LocalAppData",
            "AppData",
            "ProgramFiles(x86)",
        ]
        .iter()
        .any(|name| var.eq_ignore_ascii_case(name))
        && let Ok(base) = std::env::var(var)
    {
        return format!("{base}{rest}");
    }
    path.to_owned()
}

fn startup_status(key: &RegKey, kind: &str, name: &str) -> Option<bool> {
    let path =
        format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\{kind}");
    match key.open_subkey(path).and_then(|k| k.get_raw_value(name)) {
        Ok(value) => match value.bytes.first() {
            Some(2 | 6) => Some(true),
            Some(3 | 7) => Some(false),
            _ => None,
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => Some(true),
        _ => None,
    }
}

pub fn end_task(t: &Task) -> Result<(), String> {
    if let Some(reason) = t.end_restriction() {
        return Err(reason.into());
    }
    unsafe {
        let h = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE,
            0,
            t.pid,
        );
        if h.is_null() {
            return Err(io::Error::last_os_error().to_string());
        }
        let (mut birth, mut exit, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        let mut critical = 0;
        let result = if GetProcessTimes(h, &mut birth, &mut exit, &mut kernel, &mut user) == 0
            || IsProcessCritical(h, &mut critical) == 0
            || critical != 0
        {
            Err("Cannot safely end a protected or critical task.".into())
        } else if ((birth.dwHighDateTime as u64) << 32 | birth.dwLowDateTime as u64) / 10_000_000
            != t.started + 11_644_473_600
        {
            Err("The original task has already exited.".into())
        } else if TerminateProcess(h, 1) == 0 {
            Err(io::Error::last_os_error().to_string())
        } else {
            Ok(())
        };
        CloseHandle(h);
        result
    }
}

#[derive(Default)]
pub struct Inventory {
    pub facts: Vec<(usize, String, String)>,
    pub modules: Vec<MemoryModule>,
    pub page_files: Vec<PageFile>,
    pub displays: Vec<Display>,
    pub adapters: Vec<NetworkDevice>,
}

#[derive(serde::Deserialize)]
pub struct MemoryModule {
    pub slot: String,
    pub capacity: u64,
    pub kind: String,
    pub speed: String,
    pub manufacturer: String,
    pub part: String,
}

#[derive(serde::Deserialize)]
pub struct PageFile {
    pub name: String,
    pub used: u64,
    pub capacity: u64,
    pub peak: u64,
}

#[derive(serde::Deserialize)]
pub struct Display {
    pub name: String,
    pub driver: String,
    pub date: String,
    pub mode: String,
    pub refresh: String,
}

#[derive(serde::Deserialize)]
pub struct NetworkDevice {
    pub name: String,
    pub description: String,
    pub status: String,
    pub link: String,
}

fn parse_inventory(text: &str) -> (Inventory, BTreeMap<u32, Device>) {
    let mut inventory = Inventory::default();
    let mut devices = BTreeMap::new();
    for line in text.lines() {
        let mut parts = line.splitn(3, '|');
        let (Some(section), Some(name), Some(value)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let Ok(section) = section.parse() else {
            continue;
        };
        match (section, name) {
            (6, "module") => inventory
                .modules
                .extend(serde_json::from_str::<MemoryModule>(value)),
            (6, "pagefile") => inventory
                .page_files
                .extend(serde_json::from_str::<PageFile>(value)),
            (7, "display") => inventory
                .displays
                .extend(serde_json::from_str::<Display>(value)),
            (9, "adapter") => inventory
                .adapters
                .extend(serde_json::from_str::<NetworkDevice>(value)),
            (10, "device") => {
                if let Ok(device) = serde_json::from_str::<Device>(value) {
                    devices.insert(device.number, device);
                }
            }
            _ => inventory
                .facts
                .push((section, name.to_owned(), value.to_owned())),
        }
    }
    inventory.modules.sort_by(|a, b| a.slot.cmp(&b.slot));
    (inventory, devices)
}

pub fn inventory(data: Shared) {
    thread::spawn(move || {
        let (inventory, devices) =
            Command::new(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe")
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    include_str!("inventory.ps1"),
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map(|out| parse_inventory(&String::from_utf8_lossy(&out.stdout)))
                .unwrap_or_default();
        let gpu_details = crate::gpu::capabilities();
        let mut d = data.lock().unwrap();
        d.gpu_details = gpu_details;
        d.devices = devices;
        d.inventory = Some(inventory);
    });
}

pub fn startup(data: Shared) {
    {
        let mut d = data.lock().unwrap();
        if d.scanning_startup {
            return;
        }
        d.scanning_startup = true;
    }
    thread::spawn(move || {
        let mut entries = Vec::new();
        let firmware = RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey(r"SYSTEM\CurrentControlSet\Control\Session Manager\Power")
            .and_then(|k| k.get_value::<u32, _>("FwPOSTTime"))
            .ok()
            .filter(|ms| *ms > 0);
        for (hive, label) in [
            (HKEY_CURRENT_USER, "Current user"),
            (HKEY_LOCAL_MACHINE, "All users"),
        ] {
            for (key, kind) in [
                (r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run", "Run"),
                (
                    r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
                    "Run32",
                ),
            ] {
                let root = RegKey::predef(hive);
                if let Ok(k) = root.open_subkey(key) {
                    for (name, _) in k.enum_values().flatten() {
                        if name.is_empty() {
                            continue;
                        }
                        let path = k
                            .get_value::<String, _>(&name)
                            .map(|command| image_path(&command))
                            .unwrap_or_default();
                        let image = std::path::Path::new(&path)
                            .file_name()
                            .map(|f| f.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        entries.push(StartupItem {
                            enabled: startup_status(&root, kind, &name),
                            name,
                            source: format!("{label} / {kind}"),
                            company: file_info(&path).company,
                            image,
                        });
                    }
                }
            }
        }
        for (var, label, hive) in [
            ("APPDATA", "Current user", HKEY_CURRENT_USER),
            ("ProgramData", "All users", HKEY_LOCAL_MACHINE),
        ] {
            if let Some(root) = std::env::var_os(var)
                && let Ok(files) = std::fs::read_dir(
                    std::path::PathBuf::from(root)
                        .join(r"Microsoft\Windows\Start Menu\Programs\Startup"),
                )
            {
                for f in files.flatten() {
                    let name = f.file_name().to_string_lossy().into_owned();
                    if !name.eq_ignore_ascii_case("desktop.ini") && f.path().is_file() {
                        entries.push(StartupItem {
                            enabled: startup_status(&RegKey::predef(hive), "StartupFolder", &name),
                            name,
                            source: format!("{label} / Folder"),
                            company: String::new(),
                            image: String::new(),
                        });
                    }
                }
            }
        }
        if let Ok(packages) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(
            r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData"
        ) {
            for family in packages.enum_keys().flatten() {
                let Ok(package) = packages.open_subkey(&family) else {continue;};
                for id in package.enum_keys().flatten() {
                    let Ok(key) = package.open_subkey(&id) else {continue;};
                    if key.get_raw_value("UserEnabledStartupOnce").is_err() { continue; }
                    let Ok(state) = key.get_value::<u32,_>("State") else {continue;};
                    let enabled = match state {2|4=>Some(true),0|1|3=>Some(false),_=>None};
                    entries.push(StartupItem {
                        name:family.rsplit_once('_').map_or(family.as_str(),|(name,_)|name).to_owned(),
                        image:id, source:"Current user / Package".to_owned(),
                        company:String::new(), enabled,
                    });
                }
            }
        }
        entries.sort_by_cached_key(|s| (s.enabled != Some(true), s.name.to_lowercase()));
        let mut impact = Vec::new();
        let script = r#"[Console]::OutputEncoding=[Text.UTF8Encoding]::new(); Get-WinEvent -FilterHashtable @{LogName='Microsoft-Windows-Diagnostics-Performance/Operational';Id=101} -MaxEvents 20 -ErrorAction SilentlyContinue | ForEach-Object { $d=([xml]$_.ToXml()).Event.EventData.Data; $n=($d|Where-Object Name -eq 'Name').'#text'; $t=($d|Where-Object Name -eq 'TotalTime').'#text'; if($n -and $t){"$n|$t ms   /   $($_.TimeCreated.ToString('yyyy-MM-dd HH:mm'))"} }"#;
        if let Ok(out) = Command::new(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        {
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                if let Some((name, time)) = line.split_once('|') {
                    impact.push((name.to_owned(), time.to_owned()))
                }
            }
        }
        let mut d = data.lock().unwrap();
        d.scanning_startup = false;
        d.firmware_ms = firmware;
        d.startup = entries;
        d.impact = impact;
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn hardware_records_preserve_names_and_skip_only_the_invalid_record() {
        let (scan, _) = super::parse_inventory(
            r#"5|BIOS|A1
6|module|invalid
6|pagefile|{"name":"C:\\pagefile.sys","used":42,"peak":90,"capacity":1024}
7|display|{"name":"Display 1","driver":"1.2","date":"2025-05-06","mode":"3840 x 2160","refresh":"60 Hz"}
9|adapter|{"name":"Work | VPN","description":"Tunnel / V2","status":"Up","link":"1 Gbps"}"#,
        );
        assert_eq!(scan.facts.len(), 1);
        assert_eq!(scan.facts[0].2, "A1");
        assert!(scan.modules.is_empty());
        assert_eq!(scan.page_files[0].name, r"C:\pagefile.sys");
        assert_eq!(scan.displays[0].mode, "3840 x 2160");
        assert_eq!(scan.adapters[0].name, "Work | VPN");
        assert_eq!(scan.adapters[0].description, "Tunnel / V2");
    }

    #[test]
    fn startup_metadata_never_includes_launch_arguments() {
        assert_eq!(
            super::image_path(r#""C:\Program Files\Example\main.exe" -s"#),
            r"C:\Program Files\Example\main.exe"
        );
        assert_eq!(
            super::image_path(r"C:\App Tools\Test.EXE --open foo"),
            r"C:\App Tools\Test.EXE"
        );
        assert_eq!(super::image_path("   "), "");
    }
    #[test]
    fn matches_startup_delay_by_image_not_registration_name() {
        let mut item = super::StartupItem {
            name: "Widget".into(),
            image: "agent.EXE".into(),
            company: "Example".into(),
            source: "Current user / Run".into(),
            enabled: Some(false),
        };
        let events = [
            ("Widget".into(), "10 ms".into()),
            ("Agent.exe".into(), "50 ms".into()),
            ("agent.exe".into(), "25 ms".into()),
        ];
        assert!(item.matches("disabled") && item.matches("example"));
        assert_eq!(item.delay(&events), Some("50 ms"));
        item.image.clear();
        assert_eq!(item.delay(&events), None);
    }
}
