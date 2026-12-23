use windows::{
    Win32::{
        Graphics::{
            Direct2D::Common::D2D1_COLOR_F,
            Gdi::{
                COLOR_HOTLIGHT, COLOR_WINDOW, COLOR_WINDOWFRAME, COLOR_WINDOWTEXT, GetSysColor,
                SYS_COLOR_INDEX,
            },
        },
        UI::{
            Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
            WindowsAndMessaging::{
                SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
            },
        },
    },
    core::w,
};

use exeplain_common::Verdict;

use crate::settings;

#[derive(Clone, Copy, PartialEq)]
pub struct Theme {
    pub dark: bool,
    pub back: u32,
    pub edge: u32,
    pub line: u32,
    pub text: u32,
    pub quiet: u32,
    pub link: u32,
    pub pressed: u32,
    pub mark: u32,
}

const DARK: Theme = Theme {
    dark: true,
    back: 0x2c2c2c,
    edge: 0x4a4a4a,
    line: 0x444444,
    text: 0xf3f3f3,
    quiet: 0xb9b9b9,
    link: 0x8fcbff,
    pressed: 0x3a3a3a,
    mark: 0x111111,
};

const LIGHT: Theme = Theme {
    dark: false,
    back: 0xf9f9f9,
    edge: 0xcccccc,
    line: 0xdddddd,
    text: 0x1b1b1b,
    quiet: 0x5c5c5c,
    link: 0x005a9e,
    pressed: 0xebebeb,
    mark: 0xffffff,
};

impl Theme {
    pub fn current() -> Self {
        if high_contrast() {
            return Self {
                dark: false,
                back: system(COLOR_WINDOW),
                edge: system(COLOR_WINDOWFRAME),
                line: system(COLOR_WINDOWTEXT),
                text: system(COLOR_WINDOWTEXT),
                quiet: system(COLOR_WINDOWTEXT),
                link: system(COLOR_HOTLIGHT),
                pressed: system(COLOR_WINDOW),
                mark: system(COLOR_WINDOW),
            };
        }
        let light = settings::number(
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
        );
        if light == Some(0) { DARK } else { LIGHT }
    }

    pub fn tint(&self, verdict: Option<Verdict>) -> u32 {
        verdict.map_or(self.link, |verdict| self.tone(verdict))
    }

    pub fn tone(&self, verdict: Verdict) -> u32 {
        if *self != DARK && *self != LIGHT {
            return self.text;
        }
        match (verdict, self.dark) {
            (Verdict::Safe, true) => 0x7cc4ff,
            (Verdict::Unsafe, true) => 0xff8a80,
            (Verdict::Unsure, true) => 0xffc14d,
            (Verdict::Unchecked, true) => 0xb8b8b8,
            (Verdict::Safe, false) => 0x0067b8,
            (Verdict::Unsafe, false) => 0xc42b1c,
            (Verdict::Unsure, false) => 0x9a5b00,
            (Verdict::Unchecked, false) => 0x6b6b6b,
        }
    }
}

pub fn text_scale() -> f32 {
    let percent = settings::number(
        w!(r"Software\Microsoft\Accessibility"),
        w!("TextScaleFactor"),
    );
    percent.unwrap_or(100).clamp(100, 225) as f32 / 100.0
}

pub fn color(rgb: u32) -> D2D1_COLOR_F {
    let part = |shift: u32| ((rgb >> shift) & 0xff) as f32 / 255.0;
    D2D1_COLOR_F {
        r: part(16),
        g: part(8),
        b: part(0),
        a: 1.0,
    }
}

pub fn colorref(rgb: u32) -> u32 {
    (rgb & 0xff) << 16 | (rgb & 0xff00) | rgb >> 16
}

fn system(index: SYS_COLOR_INDEX) -> u32 {
    colorref(unsafe { GetSysColor(index) })
}

fn high_contrast() -> bool {
    let mut info = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    let asked = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            info.cbSize,
            Some((&raw mut info).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    asked.is_ok() && info.dwFlags.contains(HCF_HIGHCONTRASTON)
}
