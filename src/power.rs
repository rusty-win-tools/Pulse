use libloading::os::windows::{LOAD_LIBRARY_SEARCH_SYSTEM32, Library};
use std::{
    ptr::null_mut,
    sync::OnceLock,
    time::{Duration, Instant},
};
use windows::core::GUID;
use windows_sys::Win32::System::{Power::*, SystemServices::*};

const EFFICIENCY: u128 = 0x961cc777_2547_4f9d_8174_7d86181b8a7a;
const PERFORMANCE: u128 = 0xded574b5_45a0_4f42_8737_46345c09c238;

fn mode_name(id: u128) -> &'static str {
    match id {
        EFFICIENCY => "Best Power Efficiency",
        0 => "Balanced",
        PERFORMANCE => "Best Performance",
        0x3af9b8d9_7c97_431d_ad78_34a8bfea439f => "Better Performance",
        _ => "Custom",
    }
}

fn read_mode(name: &[u8]) -> Option<u128> {
    // Some Windows builds only export the older overlay queries.
    static LIB: OnceLock<Option<Library>> = OnceLock::new();
    let lib = LIB
        .get_or_init(|| unsafe {
            Library::load_with_flags("powrprof.dll", LOAD_LIBRARY_SEARCH_SYSTEM32).ok()
        })
        .as_ref()?;
    type GetMode = unsafe extern "system" fn(*mut GUID) -> u32;
    let query = unsafe { lib.get::<GetMode>(name) }.ok()?;
    let mut id = GUID::default();
    (unsafe { query(&mut id) } == 0).then_some(id.to_u128())
}

fn mode(source: u8, read: impl Fn(&[u8]) -> Option<u128>) -> &'static str {
    let configured = match source {
        1 => read(b"PowerGetUserConfiguredACPowerMode"),
        0 => read(b"PowerGetUserConfiguredDCPowerMode"),
        _ => None,
    };
    configured
        .or_else(|| read(b"PowerGetActualOverlayScheme"))
        .or_else(|| read(b"PowerGetEffectiveOverlayScheme"))
        .map_or("Unavailable", mode_name)
}

#[derive(Default)]
pub struct Settings {
    cached: Option<Plan>,
}

struct Plan {
    at: Instant,
    source: u8,
    mode: &'static str,
    values: Vec<(&'static str, String)>,
}

impl Settings {
    pub fn read(&mut self) -> Vec<(&'static str, String)> {
        let mut status = SYSTEM_POWER_STATUS::default();
        let ok = unsafe { GetSystemPowerStatus(&mut status) } != 0;
        let line = if ok { status.ACLineStatus } else { 255 };
        let mode = mode(line, read_mode);
        let source = match line {
            0 => "On battery",
            1 => "Plugged in",
            _ => "Unavailable",
        };
        let saver = match (ok, status.SystemStatusFlag) {
            (true, 0) => "Off",
            (true, 1) => "On",
            _ => "Unavailable",
        };
        let mut fields = vec![
            ("Power mode", mode.into()),
            ("Power source", source.into()),
            ("Energy saver", saver.into()),
        ];
        if line == 0 && status.BatteryLifeTime != u32::MAX {
            fields.push((
                "Time remaining",
                format!(
                    "{}h {}m",
                    status.BatteryLifeTime / 3600,
                    status.BatteryLifeTime / 60 % 60
                ),
            ));
        }
        if self.cached.as_ref().is_none_or(|plan| {
            plan.source != line || plan.mode != mode || plan.at.elapsed() >= Duration::from_secs(10)
        }) {
            self.cached = Some(Plan {
                at: Instant::now(),
                source: line,
                mode,
                values: base_plan(line),
            });
        }
        if let Some(plan) = &self.cached {
            fields.extend_from_slice(&plan.values);
        }
        fields
    }
}

fn base_plan(source: u8) -> Vec<(&'static str, String)> {
    let mut fields = vec![("Base power plan", String::from("Unavailable"))];
    let mut scheme = null_mut();
    unsafe {
        if PowerGetActiveScheme(null_mut(), &mut scheme) != 0 || scheme.is_null() {
            return fields;
        }
        let mut label = [0u16; 512];
        let mut len = size_of_val(&label) as u32;
        if PowerReadFriendlyName(
            null_mut(),
            scheme,
            std::ptr::null(),
            std::ptr::null(),
            label.as_mut_ptr().cast(),
            &mut len,
        ) == 0
        {
            let name = String::from_utf16_lossy(&label);
            let name = name.trim_end_matches('\0');
            if !name.is_empty() {
                fields[0].1 = name.into();
            }
        }
        fields.extend(plan_settings(&*scheme, source));
        windows_sys::Win32::Foundation::LocalFree(scheme.cast());
    }
    fields
}

fn plan_settings(scheme: &windows_sys::core::GUID, source: u8) -> Vec<(&'static str, String)> {
    let read = |group, setting| {
        let mut value = 0;
        let result = unsafe {
            match source {
                1 => PowerReadACValueIndex(null_mut(), scheme, &group, &setting, &mut value),
                0 => PowerReadDCValueIndex(null_mut(), scheme, &group, &setting, &mut value),
                _ => return None,
            }
        };
        (result == 0).then_some(value)
    };
    let cpu = |setting| read(GUID_PROCESSOR_SETTINGS_SUBGROUP, setting);
    let mut fields = Vec::new();
    if let (Some(low), Some(high)) = (
        cpu(GUID_PROCESSOR_THROTTLE_MINIMUM),
        cpu(GUID_PROCESSOR_THROTTLE_MAXIMUM),
    ) {
        fields.push(("CPU state limits", format!("{low}% - {high}%")));
    }
    if let Some(boost) = cpu(GUID_PROCESSOR_PERF_BOOST_MODE) {
        let text = match boost {
            0 => "Disabled",
            1 => "Enabled",
            2 => "Aggressive",
            3 => "Efficient enabled",
            4 => "Efficient aggressive",
            5 => "Aggressive at guaranteed",
            6 => "Efficient aggressive at guaranteed",
            _ => "Custom",
        };
        fields.push(("CPU boost", text.into()));
    }
    if let Some(policy) = read(
        GUID_PCIEXPRESS_SETTINGS_SUBGROUP,
        GUID_PCIEXPRESS_ASPM_POLICY,
    ) {
        fields.push((
            "PCIe link savings",
            match policy {
                0 => "Off",
                1 => "Moderate",
                2 => "Maximum",
                _ => "Custom",
            }
            .into(),
        ));
    }
    for (label, group, setting) in [
        (
            "Turn off display",
            GUID_VIDEO_SUBGROUP,
            GUID_VIDEO_POWERDOWN_TIMEOUT,
        ),
        ("Sleep after", GUID_SLEEP_SUBGROUP, GUID_STANDBY_TIMEOUT),
        (
            "Hibernate after",
            GUID_SLEEP_SUBGROUP,
            GUID_HIBERNATE_TIMEOUT,
        ),
        (
            "Disk idle timeout",
            GUID_DISK_SUBGROUP,
            GUID_DISK_POWERDOWN_TIMEOUT,
        ),
    ] {
        if let Some(seconds) = read(group, setting) {
            let timeout = match seconds {
                0 => "Never".into(),
                s if s % 3600 == 0 => format!("{} h", s / 3600),
                s if s % 60 == 0 => format!("{} min", s / 60),
                s => format!("{s} s"),
            };
            fields.push((label, timeout));
        }
    }
    fields
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Sensor {
    Package(u32),
    Cores(u32),
    Integrated(u32),
    Memory(u32),
    GpuBoard(usize, [u32; 3]),
    GpuChip(usize, [u32; 3]),
    Energy(String),
    Acpi(String),
}

pub type Readings = Vec<(Sensor, Option<f32>)>;

impl Sensor {
    fn energy(name: String) -> Self {
        let lower = name.to_ascii_lowercase();
        if let Some((index, domain)) = lower
            .strip_prefix("rapl_package")
            .and_then(|v| v.split_once('_'))
            && let Ok(id) = index.parse()
        {
            match domain {
                "pkg" => return Self::Package(id),
                "pp0" => return Self::Cores(id),
                "pp1" => return Self::Integrated(id),
                "dram" => return Self::Memory(id),
                _ => {}
            }
        }
        Self::Energy(name)
    }

    pub fn name(&self) -> String {
        match self {
            Self::Package(id) => format!("CPU {id} package"),
            Self::Cores(id) => format!("CPU {id} cores"),
            Self::Integrated(id) => format!("CPU {id} graphics"),
            Self::Memory(id) => format!("DRAM {id}"),
            Self::GpuChip(id, _) => format!("GPU {id} chip"),
            Self::GpuBoard(id, _) => format!("GPU {id} board"),
            Self::Energy(name) | Self::Acpi(name) => name.clone(),
        }
    }

    pub fn source(&self) -> &'static str {
        match self {
            Self::Package(_) => "RAPL / PKG",
            Self::Cores(_) => "RAPL / PP0",
            Self::Integrated(_) => "RAPL / PP1",
            Self::Memory(_) => "RAPL / DRAM",
            Self::GpuChip(..) | Self::GpuBoard(..) => "AMD ADL",
            Self::Energy(_) => "Energy Meter",
            Self::Acpi(_) => "Power Meter",
        }
    }
}

pub fn windows_readings(energy: Vec<(String, f32)>, acpi: Vec<(String, f32)>) -> Readings {
    let mut readings = Vec::with_capacity(energy.len() + acpi.len());
    for (meter, samples) in [(false, energy), (true, acpi)] {
        for (name, mw) in samples {
            if name.eq_ignore_ascii_case("_total") || name.is_empty() {
                continue;
            }
            let sensor = if meter {
                Sensor::Acpi(name)
            } else {
                Sensor::energy(name)
            };
            let watts = (mw.is_finite() && mw > 0.).then_some(mw / 1000.);
            readings.push((sensor, watts));
        }
    }
    readings.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    readings
}

pub fn reading(readings: &Readings, sensor: &Sensor) -> Option<f32> {
    readings.iter().find(|(id, _)| id == sensor)?.1
}

// Only discrete adapters pass the AMD provider's hardware check. Board power
// includes chip power, just as CPU package power includes its core domains.
pub fn subtotal(readings: &Readings) -> Option<f32> {
    let (mut cpu, mut gpu) = (false, false);
    let mut total = 0.;
    for (sensor, value) in readings {
        match sensor {
            Sensor::Package(_) => cpu = true,
            Sensor::GpuBoard(..) => gpu = true,
            Sensor::GpuChip(i, bus) if reading(readings, &Sensor::GpuBoard(*i, *bus)).is_none() => {
                gpu = true
            }
            _ => continue,
        }
        total += (*value)?;
    }
    (cpu && gpu).then_some(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watts_exclude_totals_unreported_domains_and_overlapping_rails() {
        let mut meters = windows_readings(
            vec![
                ("RAPL_Package0_PKG".into(), 85300.),
                ("rapl_package0_pp0".into(), 78765.),
                ("RAPL_Package0_DRAM".into(), 0.),
                ("_Total".into(), 120000.),
            ],
            vec![("PSU".into(), 140000.)],
        );
        assert_eq!(meters.len(), 4);
        assert_eq!(reading(&meters, &Sensor::Memory(0)), None);
        assert_eq!(reading(&meters, &Sensor::Cores(0)), Some(78.765));
        assert_eq!(subtotal(&meters), None);
        meters.push((Sensor::GpuChip(0, [3, 0, 0]), Some(39.)));
        assert_eq!(subtotal(&meters), Some(124.3));
        meters.push((Sensor::GpuBoard(0, [3, 0, 0]), Some(47.)));
        assert_eq!(subtotal(&meters), Some(132.3));
        meters.push((Sensor::Package(1), None));
        assert_eq!(subtotal(&meters), None);
    }

    #[test]
    fn settings_mode_follows_the_power_source_not_the_base_scheme() {
        let read = |name: &[u8]| match name {
            b"PowerGetUserConfiguredACPowerMode" => Some(PERFORMANCE),
            b"PowerGetUserConfiguredDCPowerMode" => Some(EFFICIENCY),
            b"PowerGetActualOverlayScheme" => Some(0),
            _ => None,
        };
        assert_eq!(mode(1, read), "Best Performance");
        assert_eq!(mode(0, read), "Best Power Efficiency");
        assert_eq!(mode(255, read), "Balanced");
        assert_eq!(mode(1, |_| None), "Unavailable");
        assert_eq!(
            mode(0, |name| (name == b"PowerGetEffectiveOverlayScheme")
                .then_some(PERFORMANCE)),
            "Best Performance"
        );
    }
}
