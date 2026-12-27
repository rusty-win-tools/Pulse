use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let path = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("pulse.ico");
    let mut icon = vec![0, 0, 1, 0, 1, 0, 64, 64, 0, 0, 1, 0, 32, 0];
    for value in [
        40u32 + 64 * 64 * 4 + 512,
        22,
        40,
        64,
        128,
        0x200001,
        0,
        16384,
        0,
        0,
        0,
        0,
    ] {
        icon.extend(value.to_le_bytes());
    }
    let points = [
        (7., 33.),
        (20., 33.),
        (27., 13.),
        (36., 50.),
        (43., 33.),
        (57., 33.),
    ];
    for y in (0..64).rev() {
        for x in 0..64 {
            let (x, y) = (x as f32, y as f32);
            let pulse = points.windows(2).any(|p| {
                let (dx, dy) = (p[1].0 - p[0].0, p[1].1 - p[0].1);
                let (a, b) = (x - p[0].0, y - p[0].1);
                let t = ((dx * a + dy * b) / (dx * dx + dy * dy)).clamp(0., 1.);
                (a - dx * t).hypot(b - dy * t) < 2.6
            });
            let outside = (x - x.clamp(15., 48.)).hypot(y - y.clamp(15., 48.)) > 14.;
            icon.extend(if outside {
                [0, 0, 0, 0]
            } else if pulse {
                [196, 228, 90, 255]
            } else {
                [41, 28, 19, 255]
            });
        }
    }
    icon.resize(icon.len() + 512, 0);
    fs::write(&path, icon).unwrap();
    println!("cargo:rerun-if-env-changed=WINDOWS_RELEASE_VERSION");
    let mut resource = winresource::WindowsResource::new();
    if let Ok(version) = env::var("WINDOWS_RELEASE_VERSION") {
        let parts: Vec<u16> = version.split('.').map(|s| s.parse().unwrap()).collect();
        assert_eq!(parts.len(), 3, "Expected major.minor.patch");
        let number = parts
            .into_iter()
            .fold(0u64, |n, v| (n << 16) | u64::from(v))
            << 16;
        resource
            .set("FileVersion", &version)
            .set("ProductVersion", &version)
            .set_version_info(winresource::VersionInfo::FILEVERSION, number)
            .set_version_info(winresource::VersionInfo::PRODUCTVERSION, number);
    }
    resource
        .set_icon(path.to_str().unwrap())
        .set("FileDescription", "Pulse - Windows performance monitor")
        .set("ProductName", "Pulse")
        .set("OriginalFilename", "Pulse.exe")
        .compile()
        .expect("Install the Windows SDK resource compiler");
}
