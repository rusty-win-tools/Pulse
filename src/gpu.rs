use windows_sys::Wdk::Graphics::Direct3D::*;
pub mod amd;

pub fn key(high: u32, low: u32) -> String {
    format!("luid_0x{high:08X}_0x{low:08X}")
}

fn label(s: &[u16]) -> String {
    String::from_utf16_lossy(&s[..s.iter().position(|v| *v == 0).unwrap_or(s.len())])
        .trim()
        .to_owned()
}

pub type Capabilities = std::collections::HashMap<String, Vec<(String, String)>>;

// Neither DXGI nor the driver registry necessarily reports the installed capacity.
// Only compare near-whole GiB figures when both sources support the same reference.
fn reserve_estimate(usable: u64, reported: u64) -> Option<(u64, u64)> {
    const GIB: u64 = 1 << 30;
    let nominal = reported.checked_next_multiple_of(GIB)?;
    let gap = nominal.checked_sub(usable)?;
    (usable >= GIB && reported >= usable && gap > 0 && gap <= (nominal / 64).min(128 << 20))
        .then_some((nominal / GIB, gap))
}

pub fn capabilities() -> Capabilities {
    use windows::{
        Win32::Graphics::{
            Direct3D::*,
            Direct3D12::*,
            Dxgi::{Common::*, *},
            Gdi::*,
        },
        core::{Interface, PCWSTR},
    };
    let mut result = Capabilities::new();
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
            return result;
        };
        let mut index = 0;
        while let Ok(adapter) = factory.EnumAdapters1(index) {
            index += 1;
            let Ok(desc) = adapter.GetDesc1() else {
                continue;
            };
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            let luid = desc.AdapterLuid;
            let fields = result
                .entry(key(luid.HighPart as u32, luid.LowPart))
                .or_default();
            let mut open = D3DKMT_OPENADAPTERFROMLUID::default();
            open.AdapterLuid.HighPart = luid.HighPart;
            open.AdapterLuid.LowPart = luid.LowPart;
            if D3DKMTOpenAdapterFromLuid(&mut open) == 0 {
                let kmt = Adapter(open.hAdapter);
                if let Some(driver) = kmt.driver_key() {
                    for (key, caption) in [
                        ("DriverVersion", "Driver version"),
                        ("DriverDate", "Driver date"),
                        ("ProviderName", "Driver provider"),
                    ] {
                        if let Ok(mut value) = driver.get_value::<String, _>(key) {
                            if key == "DriverDate"
                                && let Ok(date) =
                                    chrono::NaiveDate::parse_from_str(&value, "%m-%d-%Y")
                            {
                                value = date.to_string();
                            }
                            fields.push((caption.into(), value));
                        }
                    }
                    if desc.DedicatedSystemMemory == 0
                        && let Ok(reported) =
                            driver.get_value::<u64, _>("HardwareInformation.qwMemorySize")
                        && let Some((gib, gap)) =
                            reserve_estimate(desc.DedicatedVideoMemory as u64, reported)
                    {
                        fields.push((
                            "Estimated hardware reserve".into(),
                            format!("{:.1} MiB below {gib} GiB", gap as f64 / 1_048_576.),
                        ));
                    }
                    if let Ok(value) = driver.get_raw_value("HardwareInformation.BiosString")
                        && value.vtype == winreg::enums::REG_BINARY
                    {
                        let data: Vec<_> = value
                            .bytes
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .copied()
                            .map(u16::from_le_bytes)
                            .collect();
                        let bios = label(&data);
                        if !bios.is_empty() && bios.is_ascii() {
                            fields.push(("Firmware".into(), bios));
                        }
                    }
                }
                if let Some(caps) = kmt.query::<D3DKMT_WDDM_2_7_CAPS>(KMTQAITYPE_WDDM_2_7_CAPS) {
                    let flags = caps.Anonymous.Value;
                    let state = if flags & 2 != 0 {
                        "Enabled"
                    } else if flags & 1 != 0 {
                        "Disabled"
                    } else {
                        "Not supported"
                    };
                    fields.push(("Hardware scheduling".into(), state.into()));
                }
            }
            // Passing no output pointer checks support without constructing a D3D device.
            for (level, label) in [
                (D3D_FEATURE_LEVEL_12_2, "12.2"),
                (D3D_FEATURE_LEVEL_12_1, "12.1"),
                (D3D_FEATURE_LEVEL_12_0, "12.0"),
                (D3D_FEATURE_LEVEL_11_1, "11.1"),
                (D3D_FEATURE_LEVEL_11_0, "11.0"),
            ] {
                if D3D12CreateDevice::<_, ID3D12Device>(&adapter, level, std::ptr::null_mut())
                    .is_ok()
                {
                    fields.push((
                        "DirectX support".into(),
                        format!("DirectX 12   /   Feature level {label}"),
                    ));
                    break;
                }
            }
            fields.push((
                "PCI vendor / device".into(),
                format!(
                    "{:04X} / {:04X}   /   Revision {:02X}",
                    desc.VendorId, desc.DeviceId, desc.Revision
                ),
            ));
            if desc.DedicatedVideoMemory > 0 {
                fields.push((
                    "DXGI dedicated video memory".into(),
                    format!("{:.2} MiB", desc.DedicatedVideoMemory as f64 / 1_048_576.),
                ));
            }
            let mut n = 0;
            while let Ok(output) = adapter.EnumOutputs(n) {
                n += 1;
                let Ok(display) = output.cast::<IDXGIOutput6>().and_then(|o| o.GetDesc1()) else {
                    continue;
                };
                if !display.AttachedToDesktop.as_bool() {
                    continue;
                }
                let mut mode = DEVMODEW {
                    dmSize: size_of::<DEVMODEW>() as u16,
                    ..Default::default()
                };
                let mut detail = Vec::new();
                if EnumDisplaySettingsW(
                    PCWSTR(display.DeviceName.as_ptr()),
                    ENUM_CURRENT_SETTINGS,
                    &mut mode,
                )
                .as_bool()
                {
                    detail.push(format!("{} x {}", mode.dmPelsWidth, mode.dmPelsHeight));
                    if mode.dmDisplayFrequency > 1 {
                        detail.push(format!("{} Hz", mode.dmDisplayFrequency));
                    }
                }
                if display.BitsPerColor > 0 {
                    detail.push(format!("{} bpc", display.BitsPerColor));
                }
                let space = match display.ColorSpace {
                    DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709 => "SDR / Rec. 709",
                    DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020 => "HDR / PQ / Rec. 2020",
                    DXGI_COLOR_SPACE_RGB_FULL_G10_NONE_P709 => "scRGB",
                    _ => "",
                };
                if !space.is_empty() {
                    detail.push(space.into());
                }
                if !detail.is_empty() {
                    fields.push((
                        label(&display.DeviceName)
                            .trim_start_matches(r"\\.\")
                            .to_owned(),
                        detail.join("   /   "),
                    ));
                }
            }
        }
    }
    result
}

#[derive(Default, Clone, Debug)]
pub struct Board {
    pub name: String,
    pub key: String,
    pub temperature: Option<f32>,
    pub memory_clock: Option<u64>,
    pub clock: Option<u64>,
    pub fan: Option<u32>,
    pub power: Option<f32>,
    pub voltage: Option<u32>,
    pub max_clock: Option<u64>,
    pub max_memory_clock: Option<u64>,
    pub max_bandwidth: Option<u64>,
    pub max_pcie: Option<u64>,
    pub driver_model: Option<String>,
    pub architecture: String,
    pub bios: String,
    pub location: Option<String>,
    pub amd_pci: Option<[u32; 3]>,
    pub hotspot: Option<f32>,
    pub memory_temp: Option<f32>,
    pub dedicated: u64,
    pub shared: u64,
    pub non_budget: Option<u64>,
}
struct Adapter(u32);
impl Drop for Adapter {
    fn drop(&mut self) {
        unsafe {
            D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: self.0 });
        }
    }
}
impl Adapter {
    fn driver_key(&self) -> Option<winreg::RegKey> {
        let mut path = [0u16; 512];
        let mut len = path.len() as u32;
        let mut data = D3DKMT_QUERY_PHYSICAL_ADAPTER_PNP_KEY {
            PhysicalAdapterIndex: 0,
            PnPKeyType: D3DKMT_PNP_KEY_SOFTWARE,
            pDest: path.as_mut_ptr(),
            pCchDest: &mut len,
        };
        let mut q = D3DKMT_QUERYADAPTERINFO {
            hAdapter: self.0,
            Type: KMTQAITYPE_PHYSICALADAPTERPNPKEY,
            pPrivateDriverData: (&raw mut data).cast(),
            PrivateDriverDataSize: size_of_val(&data) as u32,
        };
        if unsafe { D3DKMTQueryAdapterInfo(&mut q) } != 0 {
            return None;
        }
        let path = label(&path).to_ascii_lowercase();
        let path = path.strip_prefix(r"\registry\machine\").unwrap_or(&path);
        if !path.starts_with(r"system\") {
            return None;
        }
        winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
            .open_subkey(path)
            .ok()
    }

    // Each call pairs the SDK's fixed query selector with its required output structure.
    unsafe fn query<T: Default>(&self, kind: KMTQUERYADAPTERINFOTYPE) -> Option<T> {
        let mut result = T::default();
        let mut q = D3DKMT_QUERYADAPTERINFO {
            hAdapter: self.0,
            Type: kind,
            pPrivateDriverData: (&raw mut result).cast(),
            PrivateDriverDataSize: size_of::<T>() as u32,
        };
        (unsafe { D3DKMTQueryAdapterInfo(&mut q) } == 0).then_some(result)
    }
}
pub fn boards() -> Vec<Board> {
    let mut entries = [D3DKMT_ADAPTERINFO::default(); 32];
    let mut args = D3DKMT_ENUMADAPTERS2 {
        NumAdapters: entries.len() as u32,
        pAdapters: entries.as_mut_ptr(),
    };
    if unsafe { D3DKMTEnumAdapters2(&mut args) } != 0 {
        return Vec::new();
    }
    let mut boards = Vec::new();
    for item in entries.iter().take(args.NumAdapters as usize) {
        let adapter = Adapter(item.hAdapter);
        // SoftwareDevice is bit 2 of D3DKMT_ADAPTERTYPE, independent of display language.
        if unsafe {
            adapter
                .query::<D3DKMT_ADAPTERTYPE>(KMTQAITYPE_ADAPTERTYPE)
                .is_some_and(|kind| kind.Anonymous.Value & 4 != 0)
        } {
            continue;
        }
        let (info, perf, node, mem) = unsafe {
            (
                adapter.query::<D3DKMT_ADAPTERREGISTRYINFO>(KMTQAITYPE_ADAPTERREGISTRYINFO),
                adapter.query::<D3DKMT_ADAPTER_PERFDATA>(KMTQAITYPE_ADAPTERPERFDATA),
                adapter.query::<D3DKMT_NODE_PERFDATA>(KMTQAITYPE_NODEPERFDATA),
                adapter
                    .query::<D3DKMT_SEGMENTSIZEINFO>(KMTQAITYPE_GETSEGMENTSIZE)
                    .unwrap_or_default(),
            )
        };
        let name = info.map(|i| label(&i.AdapterString)).unwrap_or_default();
        if name.contains("Basic Render") || (name.is_empty() && perf.is_none()) {
            continue;
        }
        let luid = item.AdapterLuid;
        let (caps, version, wddm, segments) = unsafe {
            (
                adapter.query::<D3DKMT_ADAPTER_PERFDATACAPS>(KMTQAITYPE_ADAPTERPERFDATA_CAPS),
                adapter
                    .query::<D3DKMT_GPUVERSION>(KMTQUITYPE_GPUVERSION)
                    .unwrap_or_default(),
                adapter.query::<D3DKMT_DRIVERVERSION>(KMTQAITYPE_DRIVERVERSION),
                adapter.query::<D3DKMT_SEGMENTGROUPSIZEINFO>(KMTQAITYPE_GETSEGMENTGROUPSIZE),
            )
        };
        let address = unsafe { adapter.query::<D3DKMT_ADAPTERADDRESS>(KMTQAITYPE_ADAPTERADDRESS) }
            .map(|a| [a.BusNumber, a.DeviceNumber, a.FunctionNumber]);
        let device = unsafe {
            adapter.query::<D3DKMT_QUERY_DEVICE_IDS>(KMTQAITYPE_PHYSICALADAPTERDEVICEIDS)
        };
        boards.push(Board {
            name,
            key: key(luid.HighPart as u32, luid.LowPart),
            location: address.map(|[bus, slot, func]| {
                format!("PCI bus {bus}   /   Device {slot}   /   Function {func}")
            }),
            amd_pci: address.filter(|_| device.is_some_and(|d| d.DeviceIds.VendorID == 0x1002)),
            hotspot: None,
            memory_temp: None,
            temperature: perf
                .map(|p| p.Temperature)
                .filter(|t| (1..=1500).contains(t))
                .map(|t| t as f32 / 10.),
            memory_clock: perf
                .map(|p| p.MemoryFrequency / 1_000_000)
                .filter(|v| *v > 0),
            clock: node.map(|p| p.Frequency / 1_000_000).filter(|v| *v > 0),
            fan: perf.map(|p| p.FanRPM).filter(|v| *v > 0 && *v < 50000),
            power: perf
                .map(|p| p.Power)
                .filter(|v| (1..=3000).contains(v))
                .map(|v| v as f32 / 10.),
            voltage: node.map(|p| p.Voltage).filter(|v| (1..=5000).contains(v)),
            max_clock: node.map(|p| p.MaxFrequency / 1_000_000).filter(|v| *v > 0),
            max_memory_clock: perf
                .map(|p| p.MaxMemoryFrequency / 1_000_000)
                .filter(|v| *v > 0),
            max_bandwidth: caps.map(|c| c.MaxMemoryBandwidth).filter(|v| *v > 0),
            max_pcie: caps.map(|c| c.MaxPCIEBandwidth).filter(|v| *v > 0),
            driver_model: wddm
                .filter(|v| *v >= 1000)
                .map(|v| format!("WDDM {}.{}", v / 1000, v / 100 % 10)),
            architecture: label(&version.GpuArchitecture),
            bios: label(&version.BiosVersion),
            dedicated: mem
                .DedicatedVideoMemorySize
                .saturating_add(mem.DedicatedSystemMemorySize),
            shared: mem.SharedSystemMemorySize,
            non_budget: segments.map(|s| s.NonBudgetMemory).filter(|v| *v > 0),
        });
    }
    boards
}

#[cfg(test)]
mod tests {
    #[test]
    fn reserve_requires_corroborated_near_nominal_video_memory() {
        let nominal = 16u64 << 30;
        let gap = 49_053_696;
        assert_eq!(
            super::reserve_estimate(nominal - gap, nominal - (16 << 20)),
            Some((16, gap))
        );
        assert_eq!(
            super::reserve_estimate(nominal - gap, nominal - (64 << 20)),
            None
        );
        assert_eq!(super::reserve_estimate(512 << 20, 512 << 20), None);
        assert_eq!(
            super::reserve_estimate(nominal - (512 << 20), nominal),
            None
        );
        assert_eq!(super::reserve_estimate(nominal, nominal), None);
    }

    #[test]
    #[ignore = "uses live Windows performance counters"]
    fn sample_hardware() {
        println!("Graphics capability: {:?}", super::capabilities());
        let mut counters = crate::counters::Counters::new();
        let mut network = crate::network::Tracker::default();
        network.sample(1.);
        std::thread::sleep(std::time::Duration::from_secs(2));
        for link in network.sample(2.) {
            println!(
                "Network {} {} connected={} hardware={} link={:?} rate={:?} signal={:?}",
                link.name,
                link.kind,
                link.connected,
                link.hardware,
                link.link,
                link.rate,
                link.wireless
            );
        }
        let mut boards = super::boards();
        let mut frame = counters.sample(&boards);
        super::amd::Provider::default().sample(&mut boards, &mut frame.meters);
        println!(
            "Power: {:?} / {:?} / {:?} / {:?}",
            crate::power::Settings::default().read(),
            frame.meters,
            frame.idle_states,
            frame.thermal
        );
        println!(
            "Process V2: {} rows, {:?}; user / kernel {:?} / {:?} on {} LPs, compressed {:?}, commit {:?}, performance {:?}",
            frame.process_stats.len(),
            frame.process_stats.get(&std::process::id()),
            frame.user_time,
            frame.kernel_time,
            frame.cpu_modes.len(),
            frame.compressed,
            frame.commit_load,
            frame.performance
        );
        for b in boards {
            println!(
                "{b:?} / allocated {:?} / {} engine(s)",
                frame.graphics_memory.get(&b.key),
                frame
                    .engines
                    .keys()
                    .filter(|k| k.starts_with(&b.key))
                    .count()
            );
        }
        for (name, v) in frame.drives {
            println!("Disk {name} {v:?}");
            if let Some(percent) = v[0] {
                assert!((0.0..=100.).contains(&percent))
            }
        }
        for value in frame.engines.values() {
            assert!((0.0..=100.).contains(value))
        }
    }
}
