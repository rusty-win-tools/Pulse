use super::*;
use crate::{desktop::NetworkDevice, network::Adapter};
use std::collections::BTreeMap;

struct Interface<'a> {
    name: &'a str,
    description: &'a str,
    status: &'a str,
    link: String,
    connected: bool,
    live: Option<&'a Adapter>,
}

fn link_speed(bits: u64) -> Option<String> {
    if matches!(bits, 0 | u64::MAX) {
        return None;
    }
    let mut value = bits as f64;
    for unit in ["bps", "Kbps", "Mbps", "Gbps", "Tbps"] {
        if value < 1000. || unit == "Tbps" {
            let digits = format!("{value:.2}");
            return Some(format!(
                "{} {unit}",
                digits.trim_end_matches('0').trim_end_matches('.')
            ));
        }
        value /= 1000.;
    }
    None
}

fn interfaces<'a>(live: &'a [Adapter], scanned: &'a [NetworkDevice]) -> Vec<Interface<'a>> {
    let mut remaining: BTreeMap<_, _> =
        scanned.iter().map(|a| (a.name.to_lowercase(), a)).collect();
    let mut rows = Vec::new();
    for a in live {
        let scan = remaining.remove(&a.name.to_lowercase());
        let status = scan.map(|s| s.status.as_str()).unwrap_or_default();
        let link = a
            .connected
            .then(|| link_speed(a.link[0]))
            .flatten()
            .or_else(|| scan.map(|s| s.link.clone()).filter(|v| !v.is_empty()))
            .unwrap_or_else(|| "N/A".into());
        rows.push(Interface {
            name: &a.name,
            description: if a.description.is_empty() {
                scan.map_or("", |s| s.description.as_str())
            } else {
                &a.description
            },
            status: if a.connected {
                "Connected"
            } else if status.is_empty() || status == "Up" {
                "Inactive"
            } else {
                status
            },
            link,
            connected: a.connected,
            live: Some(a),
        });
    }
    // Some disabled adapters only appear in Get-NetAdapter, not the live counters.
    for a in remaining.into_values() {
        rows.push(Interface {
            name: &a.name,
            description: &a.description,
            connected: a.status == "Up",
            status: match a.status.as_str() {
                "" => "N/A",
                "Up" => "Connected",
                status => status,
            },
            link: if a.link.is_empty() {
                "N/A".into()
            } else {
                a.link.clone()
            },
            live: None,
        });
    }
    rows.sort_by_cached_key(|a| {
        (
            !a.connected,
            !a.live.is_some_and(|v| v.hardware),
            a.name.to_lowercase(),
        )
    });
    rows
}

impl Dashboard {
    pub(super) fn adapter_list(
        &self,
        d: &monitor::Data,
        f: &Frame,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let scanned = d
            .inventory
            .as_ref()
            .map_or(&[][..], |scan| &scan.adapters[..]);
        let rows = interfaces(&f.adapters, scanned);
        let connected = rows.iter().filter(|a| a.connected).count();
        let mut tools = t
            .section("Network adapters", rows.len())
            .flex_wrap()
            .child(t.tag(format!("{connected} connected"), t.accent))
            .child(div().flex_1());
        if !f.adapters.is_empty() {
            tools = tools.child(t.button("compare-interfaces", "Compare", false).on_click(
                cx.listener(|this, _, _, cx| {
                    this.interface = None;
                    this.compare_interfaces = true;
                    this.to_top();
                    cx.notify()
                }),
            ));
        }
        let panel = t
            .panel()
            .child(tools.child(self.rescan(d.inventory.is_none(), t, cx)));
        if rows.is_empty() {
            return panel.child(t.dim(if d.inventory.is_none() {
                "Reading network adapters..."
            } else {
                "Windows did not report any network interfaces."
            }));
        }
        let body = self.layout.body;
        let separate = body >= 1130.;
        let name_width = (body * 0.21).min(350.);
        let kind = body >= 940.;
        let mtu = body >= 1360.;
        let activity = body >= 1510.;
        let status = if t.large { 136. } else { 116. };
        let link = if t.large { 120. } else { 96. };
        let rate = if t.large { 126. } else { 104. };
        let mut heading = t.heading();
        if separate {
            heading = heading
                .child(cell("Interface", name_width).text_left())
                .child(text_cell("Adapter"));
        } else {
            heading = heading.child(text_cell("Interface"));
        }
        if kind {
            heading = heading.child(cell("Type", 136.).text_left());
        }
        heading = heading.child(cell("Status", status).text_left());
        if mtu {
            heading = heading.child(cell("MTU", 80.));
        }
        heading = heading.child(cell("Link speed", link));
        if activity {
            heading = heading.child(cell("Traffic", 120.));
        }
        let mut table = t.table(
            heading
                .child(cell("Download", rate))
                .child(cell("Upload", rate))
                .child(div().w(px(20.)).flex_shrink_0()),
        );
        for (i, a) in rows.into_iter().enumerate() {
            let mut line = t.table_row(i).h(px(if separate {
                t.scale.row
            } else {
                t.scale.detail_row()
            }));
            if separate {
                line = line
                    .child(
                        cell(a.name, name_width)
                            .text_left()
                            .font_weight(FontWeight::SEMIBOLD)
                            .id(("net-name", i))
                            .tooltip(t.hint(a.name)),
                    )
                    .child(
                        text_cell(a.description)
                            .text_color(rgb(t.sub))
                            .id(("net-owner", i))
                            .tooltip(t.hint(a.description)),
                    );
            } else {
                line = line.child(t.named_cell(("net-name", i), a.name, a.description));
            }
            if kind {
                line = line.child(cell(a.live.map_or("N/A", |v| v.kind), 136.).text_left());
            }
            line = line.child(t.status_cell(
                a.status,
                if a.connected { t.accent } else { t.sub },
                status,
            ));
            if mtu {
                line = line.child(cell(
                    a.live.map_or_else(|| "N/A".into(), |v| v.mtu.to_string()),
                    80.,
                ));
            }
            line = line.child(cell(a.link, link));
            if activity {
                let mut plot = div().w(px(120.)).flex_shrink_0();
                if let Some(live) = a.live.filter(|v| v.connected) {
                    let points = d
                        .network_history
                        .iter()
                        .map(|frame| {
                            let [rx, tx] = *frame.get(&live.id)?;
                            Some(rx? + tx?)
                        })
                        .collect();
                    plot = plot.child(
                        t.plot(Trend::new(points, t.series(4), Unit::Rate).height(tokens::SPARK)),
                    );
                }
                line = line.child(plot);
            }
            for direction in 0..2 {
                let value = a.live.and_then(|v| v.rate[direction]);
                let color = if value.is_some() {
                    t.series(3 + direction)
                } else {
                    t.sub
                };
                line = line.child(cell(monitor::throughput(value), rate).text_color(rgb(color)));
            }
            if let Some(live) = a.live {
                let id = live.id;
                table = table.child(
                    line.id(("adapter", id as usize))
                        .cursor_pointer()
                        .hover(move |s| s.bg(rgb(t.hover)))
                        .child(icon("\u{e76c}").text_color(rgb(t.sub)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.interface = Some(id);
                            this.to_top();
                            cx.notify();
                        })),
                );
            } else {
                table = table.child(line.child(div().w(px(20.)).flex_shrink_0()));
            }
        }
        panel.child(table)
    }
}

#[cfg(test)]
mod tests {
    use super::{Adapter, NetworkDevice, interfaces, link_speed};

    #[test]
    fn adapters_merge_by_alias_and_live_status_wins_without_losing_scan_only_rows() {
        let live = [Adapter {
            name: "Wi-Fi".into(),
            connected: true,
            link: [2_400_000_000, 800_000_000],
            ..Default::default()
        }];
        let scan = ["Ethernet", "WI-FI"].map(|name| NetworkDevice {
            name: name.into(),
            description: "Controller / revision B".into(),
            status: "Disconnected".into(),
            link: "1 Gbps".into(),
        });
        let rows = interfaces(&live, &scan);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].name, "Wi-Fi");
        assert_eq!(rows[0].status, "Connected");
        assert_eq!(rows[0].link, "2.4 Gbps");
        assert_eq!(rows[0].description, scan[1].description);
        assert_eq!(rows[1].status, "Disconnected");
        assert!(rows[1].live.is_none());
        assert_eq!(link_speed(u64::MAX), None);
    }
}
