// Measurements are logical pixels. GPUI applies Windows display scaling once.
pub(super) const SPACE: f32 = 4.;
pub(super) const GAP: f32 = 3. * SPACE;
pub(super) const CARD_RADIUS: f32 = 14.;
pub(super) const CONTROL_RADIUS: f32 = 8.;
pub(super) const TAG_RADIUS: f32 = 6.;
pub(super) const ICON: f32 = 16.;
pub(super) const ICON_RAIL: f32 = 17. * SPACE;
pub(super) const SECTION: f32 = 18.;
pub(super) const PLOT: f32 = 60.;
pub(super) const COLUMN_GAP: f32 = 2. * SPACE;
pub(super) const ROW_INSET: f32 = 3. * SPACE;
pub(super) const CELL_INSET: f32 = 1.5 * SPACE;
pub(super) const TEXT_COLUMN: f32 = 112. * SPACE;
pub(super) const PREFERRED_BODY: f32 = 1824.;
pub(super) const MAX_RAIL: f32 = 800.;
pub(super) const DUAL_RAIL: f32 = 600.;
pub(super) const SPARK: f32 = 32.;

#[derive(Clone, Copy)]
pub(super) struct Scale {
    pub inset: f32,
    pub gap: f32,
    pub row: f32,
    pub control: f32,
    pub body: f32,
    pub label: f32,
    pub caption: f32,
    pub value: f32,
    pub heading: f32,
}

const REGULAR: Scale = Scale {
    inset: 16.,
    gap: 16.,
    row: 40.,
    control: 36.,
    body: 14.,
    label: 13.,
    caption: 12.,
    value: 27.,
    heading: 26.,
};
const SPACIOUS: Scale = Scale {
    inset: 20.,
    gap: 20.,
    row: 46.,
    control: 40.,
    body: 16.,
    label: 14.,
    caption: 13.,
    value: 31.,
    heading: 30.,
};
impl Scale {
    pub fn new(large: bool) -> Self {
        if large { SPACIOUS } else { REGULAR }
    }
    pub fn detail_row(self) -> f32 {
        self.row + self.body
    }
}

#[derive(Clone, Copy)]
pub(super) struct Theme {
    pub base: u32,
    pub panel: u32,
    pub surface: u32,
    pub line: u32,
    pub ink: u32,
    pub sub: u32,
    pub accent: u32,
    pub hover: u32,
    pub danger: u32,
    pub warning: u32,
    pub scale: Scale,
    pub light: bool,
    pub large: bool,
    series: [u32; 5],
}

impl Theme {
    pub(super) fn new(light: bool, large: bool) -> Self {
        let scale = Scale::new(large);
        if light {
            Self {
                base: 0xeff3f8,
                panel: 0xffffff,
                surface: 0xf4f7fb,
                line: 0xdbe2ec,
                ink: 0x142136,
                sub: 0x4b6079,
                accent: 0x006c5b,
                hover: 0xdbf3ec,
                danger: 0xb52645,
                warning: 0x96510a,
                series: [0x006e61, 0x7248bb, 0x994e0d, 0x1265b1, 0xa82d6d],
                scale,
                light,
                large,
            }
        } else {
            Self {
                base: 0x090e17,
                panel: 0x111a28,
                surface: 0x182436,
                line: 0x253347,
                ink: 0xf0f5fc,
                sub: 0xa9bad0,
                accent: 0x60e6c4,
                hover: 0x153633,
                danger: 0xff8295,
                warning: 0xffbd71,
                series: [0x39d5b7, 0xae97ff, 0xffb86a, 0x61baff, 0xf38fbd],
                scale,
                light,
                large,
            }
        }
    }
    pub(super) fn series(self, index: usize) -> u32 {
        self.series[index % self.series.len()]
    }
    pub(super) fn capacity(self, used: f32) -> u32 {
        if used >= 90. {
            self.danger
        } else if used >= 80. {
            self.warning
        } else {
            self.series(0)
        }
    }
}
