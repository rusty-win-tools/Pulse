use std::{
    collections::HashMap,
    net::{Ipv4Addr, Ipv6Addr},
    ptr::null_mut,
};
use windows::Win32::{
    Foundation::HANDLE,
    NetworkManagement::{
        IpHelper::*,
        Ndis::{IfOperStatusUp, MediaConnectStateDisconnected},
        WiFi::*,
    },
    Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC},
};

pub type Traffic = HashMap<u64, [Option<f32>; 2]>;

#[derive(Default)]
pub struct Tracker {
    previous: HashMap<u64, [u64; 4]>,
}

#[derive(Default)]
pub struct Adapter {
    pub id: u64,
    pub name: String,
    pub description: String,
    pub connected: bool,
    pub hardware: bool,
    pub kind: &'static str,
    pub wireless: Option<Wireless>,
    pub link: [u64; 2],
    pub rate: [Option<f32>; 2],
    pub packet_rate: [Option<f32>; 2],
    pub packets: [u64; 2],
    pub totals: [u64; 2],
    pub errors: [u64; 2],
    pub discarded: [u64; 2],
    pub mtu: u32,
    pub addresses: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Signal(u8),
    Disconnected,
    Unavailable,
}

impl Link {
    pub fn percent(self) -> Option<u8> {
        match self {
            Self::Signal(value) => Some(value),
            _ => None,
        }
    }
}

#[derive(Debug)]
pub struct Wireless {
    pub link: Link,
    pub detail: String,
}

impl Wireless {
    fn unavailable(code: u32) -> Self {
        use windows_sys::Win32::Foundation::*;
        let reason = match code {
            ERROR_NOT_SUPPORTED | ERROR_INVALID_PARAMETER => {
                "Live link quality requires Windows 11 24H2 or later and driver support.".into()
            }
            ERROR_SERVICE_NOT_ACTIVE => "The Windows WLAN service is not running.".into(),
            ERROR_ACCESS_DENIED => "Windows denied access to link quality.".into(),
            0 => "Windows returned no usable link quality.".into(),
            _ => format!("Link quality unavailable (Windows error {code})."),
        };
        Self {
            link: Link::Unavailable,
            detail: format!("Wi-Fi signal N/A   /   {reason}"),
        }
    }
}

fn text(s: &[u16]) -> String {
    String::from_utf16_lossy(&s[..s.iter().position(|v| *v == 0).unwrap_or(s.len())])
}

fn addresses() -> HashMap<u32, Vec<String>> {
    let mut result = HashMap::<u32, Vec<String>>::new();
    let mut table = null_mut();
    unsafe {
        if GetUnicastIpAddressTable(AF_UNSPEC, &mut table).is_err() || table.is_null() {
            return result;
        }
        for row in std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize)
        {
            let ip = match row.Address.si_family {
                AF_INET => {
                    Ipv4Addr::from(row.Address.Ipv4.sin_addr.S_un.S_addr.to_ne_bytes()).to_string()
                }
                AF_INET6 => Ipv6Addr::from(row.Address.Ipv6.sin6_addr.u.Byte).to_string(),
                _ => continue,
            };
            result
                .entry(row.InterfaceIndex)
                .or_default()
                .push(format!("{ip}/{}", row.OnLinkPrefixLength));
        }
        FreeMibTable(table.cast());
    }
    result
}

// WLAN_REALTIME_CONNECTION_QUALITY from the 24H2 SDK, not in the pinned bindings.
fn decode_quality(fields: &[u32]) -> Option<Wireless> {
    let &[phy, quality @ 0..=100, _, _, _, links, ref rest @ ..] = fields else {
        return None;
    };
    let mode = [
        (dot11_phy_type_ht, "802.11n"),
        (dot11_phy_type_vht, "802.11ac"),
        (dot11_phy_type_he, "802.11ax"),
        (dot11_phy_type_eht, "802.11be"),
    ]
    .into_iter()
    .find_map(|(id, label)| (id.0 == phy as i32).then_some(label))
    .unwrap_or("Wi-Fi");
    let mut detail = format!("{mode}   /   Signal {quality}%");
    // The first link starts with ID + padding, MHz, bandwidth, RSSI.
    if links > 0
        && let [_, mhz, _, rssi, ..] = rest
        && *mhz > 0
    {
        detail.push_str(&format!("   /   {mhz} MHz   /   {} dBm", *rssi as i32));
    }
    Some(Wireless {
        link: Link::Signal(quality as u8),
        detail,
    })
}

// Query only the current link, without requesting SSIDs, location or a network scan.
fn wireless(guid: &windows::core::GUID) -> Wireless {
    const REALTIME_CONNECTION_QUALITY: WLAN_INTF_OPCODE = WLAN_INTF_OPCODE(19);
    let mut client = HANDLE::default();
    let (mut version, mut size) = (0, 0);
    let mut data = null_mut();
    unsafe {
        let status = WlanOpenHandle(2, None, &mut version, &mut client);
        if status != 0 {
            return Wireless::unavailable(status);
        }
        let status = WlanQueryInterface(
            client,
            guid,
            REALTIME_CONNECTION_QUALITY,
            None,
            &mut size,
            &mut data,
            None,
        );
        WlanCloseHandle(client, None);
        if status != 0 || data.is_null() {
            return Wireless::unavailable(status);
        }
        let result = decode_quality(std::slice::from_raw_parts(
            data.cast::<u32>(),
            size as usize / 4,
        ));
        WlanFreeMemory(data);
        result.unwrap_or_else(|| Wireless::unavailable(0))
    }
}

fn deltas(previous: Option<&[u64; 4]>, current: [u64; 4], elapsed: f32) -> [Option<f32>; 4] {
    if !elapsed.is_finite() || elapsed <= 0. {
        return [None; 4];
    }
    std::array::from_fn(|i| Some(current[i].checked_sub(previous?[i])? as f32 / elapsed))
}

impl Tracker {
    pub fn sample(&mut self, elapsed: f32) -> Vec<Adapter> {
        let mut addresses = addresses();
        let mut adapters = Vec::new();
        let mut next = HashMap::new();
        let mut table = null_mut();
        unsafe {
            if GetIfTable2(&mut table).is_err() || table.is_null() {
                self.previous.clear();
                return adapters;
            }
            for r in
                std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize)
            {
                let flags = r.InterfaceAndOperStatusFlags._bitfield;
                let hardware = flags & 1 != 0;
                let connected = r.OperStatus == IfOperStatusUp
                    && (hardware
                        || addresses.contains_key(&r.InterfaceIndex)
                        || r.Type == IF_TYPE_TUNNEL);
                // Skip NDIS filters, endpoints, loopback and dormant tunnel pseudo-interfaces.
                if flags & 0x82 != 0
                    || r.Type == IF_TYPE_SOFTWARE_LOOPBACK
                    || (!hardware
                        && !connected
                        && !matches!(r.Type, IF_TYPE_ETHERNET_CSMACD | IF_TYPE_PROP_VIRTUAL))
                {
                    continue;
                }
                let id = r.InterfaceLuid.Value;
                let packets = [
                    r.InUcastPkts.saturating_add(r.InNUcastPkts),
                    r.OutUcastPkts.saturating_add(r.OutNUcastPkts),
                ];
                let counters = [r.InOctets, r.OutOctets, packets[0], packets[1]];
                let [rx, tx, rx_packets, tx_packets] = if connected {
                    next.insert(id, counters);
                    deltas(self.previous.get(&id), counters, elapsed)
                } else {
                    [None; 4]
                };
                adapters.push(Adapter {
                    id,
                    name: text(&r.Alias),
                    description: text(&r.Description),
                    connected,
                    hardware,
                    kind: match r.Type {
                        IF_TYPE_IEEE80211 => "Wi-Fi",
                        IF_TYPE_ETHERNET_CSMACD if hardware => "Ethernet",
                        IF_TYPE_ETHERNET_CSMACD => "Virtual Ethernet",
                        IF_TYPE_TUNNEL => "Tunnel",
                        IF_TYPE_WWANPP | IF_TYPE_WWANPP2 => "Cellular",
                        IF_TYPE_PROP_VIRTUAL => "Virtual",
                        _ => "Network",
                    },
                    wireless: (r.Type == IF_TYPE_IEEE80211).then(|| {
                        if connected {
                            wireless(&r.InterfaceGuid)
                        } else if r.MediaConnectState == MediaConnectStateDisconnected {
                            Wireless {
                                link: Link::Disconnected,
                                detail: "Wi-Fi disconnected   /   No current signal".into(),
                            }
                        } else {
                            Wireless {
                                link: Link::Unavailable,
                                detail: "Wi-Fi signal N/A   /   The adapter is not active.".into(),
                            }
                        }
                    }),
                    link: [r.ReceiveLinkSpeed, r.TransmitLinkSpeed],
                    rate: [rx, tx],
                    packet_rate: [rx_packets, tx_packets],
                    packets,
                    totals: [r.InOctets, r.OutOctets],
                    errors: [r.InErrors, r.OutErrors],
                    discarded: [r.InDiscards, r.OutDiscards],
                    mtu: r.Mtu,
                    addresses: addresses
                        .remove(&r.InterfaceIndex)
                        .unwrap_or_default()
                        .join("     "),
                });
            }
            FreeMibTable(table.cast());
        }
        self.previous = next;
        adapters.sort_by(|a, b| {
            b.connected
                .cmp(&a.connected)
                .then_with(|| b.hardware.cmp(&a.hardware))
                .then_with(|| a.name.cmp(&b.name))
        });
        adapters
    }
}

#[cfg(test)]
mod tests {
    use super::{Link, decode_quality};

    #[test]
    fn quality_uses_the_live_percentage_not_rssi_or_a_missing_field() {
        let point = decode_quality(&[7, 65, 0, 0, 0, 1, 0, 5180, 80, (-68i32) as u32]).unwrap();
        assert_eq!(point.link, Link::Signal(65));
        assert!(point.detail.contains("-68 dBm"));
        assert_eq!(decode_quality(&[0; 6]).unwrap().link.percent(), Some(0));
        assert!(decode_quality(&[0; 5]).is_none());
        assert!(decode_quality(&[0, 101, 0, 0, 0, 0]).is_none());
    }

    #[test]
    fn fresh_or_reset_counters_do_not_generate_traffic_spikes() {
        let now = [40, 90, 7, 10];
        assert_eq!(super::deltas(None, now, 2.), [None; 4]);
        assert_eq!(super::deltas(Some(&now), now, 0.), [None; 4]);
        assert_eq!(
            super::deltas(Some(&[80, 50, 5, 10]), now, 2.),
            [None, Some(20.), Some(1.), Some(0.)]
        );
    }
}
