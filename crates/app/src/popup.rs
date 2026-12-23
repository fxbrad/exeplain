use exeplain_common::{Answer, FactKind, Source, Verdict};
use windows::{
    Win32::{
        Foundation::{HWND, RECT},
        Graphics::{
            Direct2D::{
                Common::{
                    D2D_RECT_F, D2D_SIZE_F, D2D_SIZE_U, D2D1_ALPHA_MODE_IGNORE,
                    D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED, D2D1_PIXEL_FORMAT,
                },
                D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_SMALL, D2D1_CAP_STYLE_ROUND,
                D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_FACTORY_TYPE_SINGLE_THREADED,
                D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_LINE_JOIN_ROUND,
                D2D1_RENDER_TARGET_PROPERTIES, D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES,
                D2D1_SWEEP_DIRECTION_CLOCKWISE, D2D1CreateFactory, ID2D1DCRenderTarget,
                ID2D1Factory, ID2D1HwndRenderTarget, ID2D1PathGeometry, ID2D1RenderTarget,
                ID2D1SolidColorBrush, ID2D1StrokeStyle,
            },
            DirectWrite::{
                DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_METRICS,
                DWRITE_TEXT_RANGE, DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
                IDWriteTextLayout,
            },
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::HDC,
        },
    },
    core::{Result, w},
};
use windows_numerics::{Matrix3x2, Vector2};

use crate::{
    checks::Outcome,
    reading::Step,
    theme::{Theme, color},
};

const WIDE: f32 = 320.0;
const HEAD: f32 = 36.0;
const PAD: f32 = 10.0;
const ICON: f32 = 20.0;
const GAP: f32 = 8.0;
const BUTTON_PAD: f32 = 10.0;
const ALWAYS_SHOWN: &[FactKind] = &[
    FactKind::Network,
    FactKind::Passwords,
    FactKind::Startup,
    FactKind::Publisher,
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    Check,
    Why,
    Stop,
}

pub struct Content {
    pub verdict: Verdict,
    pub headline: String,
    summary: String,
    facts: Vec<(String, String, bool)>,
    buttons: Vec<(Action, &'static str)>,
    pub more: bool,
}

impl Content {
    pub fn busy(headline: String, buttons: Vec<(Action, &'static str)>) -> Self {
        Self {
            verdict: Verdict::Unchecked,
            headline,
            summary: String::new(),
            facts: vec![],
            buttons,
            more: false,
        }
    }

    pub fn at(step: Step) -> Option<Self> {
        match step {
            Step::Waiting => None,
            Step::Fetching(percent) => Some(Self::busy(
                format!("Downloading the AI… {percent}%"),
                vec![(Action::Stop, "Stop")],
            )),
            Step::Reading => Some(Self::busy("Reading it now…".into(), vec![])),
        }
    }

    pub fn new(outcome: &Outcome, problem: Option<&str>, more: bool) -> Self {
        let verdict = outcome.verdict();
        let mut summary = problem.unwrap_or(outcome.summary()).to_string();
        let mut facts = vec![];
        if let Outcome::Checked(report) = outcome {
            for part in &report.unread {
                summary.push('\n');
                summary.push_str(part);
            }
            if report.source == Source::Reader {
                summary.push_str("\nThe AI on this PC wrote this, and it can be wrong.");
            }
            for fact in &report.facts {
                if fact.answer == Answer::Unknown && !ALWAYS_SHOWN.contains(&fact.kind) {
                    continue;
                }
                let strong = fact.kind != FactKind::Publisher && fact.answer == Answer::Yes;
                facts.push((fact.kind.label().to_string(), fact.text(), strong));
            }
        }
        let mut buttons = vec![];
        if outcome.undecided().is_some() {
            buttons.push((Action::Check, "Check it"));
        }
        buttons.push((Action::Why, if more { "Less" } else { "Why?" }));
        Self {
            verdict,
            headline: verdict.headline().into(),
            summary,
            facts,
            buttons,
            more,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Ink {
    Text,
    Quiet,
    Link,
    Strong,
}

struct Piece {
    text: IDWriteTextLayout,
    x: f32,
    y: f32,
    ink: Ink,
}

pub struct Layout {
    pub width: f32,
    pub height: f32,
    pub buttons: Vec<(Action, D2D_RECT_F)>,
    verdict: Verdict,
    more: bool,
    pieces: Vec<Piece>,
}

pub struct Painter {
    draw: ID2D1Factory,
    write: IDWriteFactory,
    normal: IDWriteTextFormat,
    bold: IDWriteTextFormat,
    page: ID2D1PathGeometry,
    round: ID2D1StrokeStyle,
    target: Option<ID2D1HwndRenderTarget>,
}

impl Painter {
    pub fn new() -> Result<Self> {
        unsafe {
            let draw: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let format = |weight| {
                write.CreateTextFormat(
                    w!("Segoe UI"),
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    13.0,
                    w!("en-GB"),
                )
            };
            let round = draw.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    dashCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 10.0,
                    ..Default::default()
                },
                None,
            )?;
            Ok(Self {
                normal: format(DWRITE_FONT_WEIGHT_NORMAL)?,
                bold: format(DWRITE_FONT_WEIGHT_SEMI_BOLD)?,
                page: page(&draw)?,
                round,
                draw,
                write,
                target: None,
            })
        }
    }

    pub fn layout(&self, content: &Content) -> Result<Layout> {
        let mut pieces = vec![];
        let (headline, headline_size) = self.text(&content.headline, true, 13.0, f32::MAX)?;
        let text_x = PAD + ICON + GAP;
        pieces.push(Piece {
            text: headline,
            x: text_x,
            y: (HEAD - headline_size.height) / 2.0,
            ink: Ink::Text,
        });
        let mut width = text_x + headline_size.width + PAD + 2.0;
        let mut height = HEAD;
        let mut labels = vec![];
        for (action, label) in &content.buttons {
            let (text, size) = self.text(label, *action == Action::Check, 13.0, f32::MAX)?;
            labels.push((*action, text, size));
        }
        if !labels.is_empty() {
            let room: f32 = labels
                .iter()
                .map(|(_, _, size)| size.width + BUTTON_PAD * 2.0)
                .sum();
            width = text_x + headline_size.width + GAP + room + 4.0;
            if content.more {
                width = width.max(WIDE);
            }
        }
        let mut buttons = vec![];
        let mut right = width - 4.0;
        for (action, text, size) in labels.into_iter().rev() {
            let left = right - size.width - BUTTON_PAD * 2.0;
            pieces.push(Piece {
                text,
                x: left + BUTTON_PAD,
                y: (HEAD - size.height) / 2.0,
                ink: Ink::Link,
            });
            let area = D2D_RECT_F {
                left,
                top: 3.0,
                right,
                bottom: HEAD - 3.0,
            };
            buttons.push((action, area));
            right = left;
        }
        if content.more {
            let inner = width - PAD * 2.0;
            let mut y = HEAD + 9.0;
            let (text, size) = self.text(&content.summary, false, 13.0, inner)?;
            pieces.push(Piece {
                text,
                x: PAD,
                y,
                ink: Ink::Text,
            });
            y += size.height + 9.0;
            let mut labels = vec![];
            let mut widest = 0.0f32;
            for (label, _, _) in &content.facts {
                let (text, size) = self.text(label, false, 13.0, f32::MAX)?;
                widest = widest.max(size.width);
                labels.push(text);
            }
            let value_x = PAD + widest + 14.0;
            for (label, (_, value, strong)) in labels.into_iter().zip(&content.facts) {
                pieces.push(Piece {
                    text: label,
                    x: PAD,
                    y,
                    ink: Ink::Quiet,
                });
                let (text, size) =
                    self.text(value, *strong, 13.0, (width - PAD - value_x).max(40.0))?;
                pieces.push(Piece {
                    text,
                    x: value_x,
                    y,
                    ink: if *strong { Ink::Strong } else { Ink::Text },
                });
                y += size.height + 4.0;
            }
            height = y + 6.0;
        }
        Ok(Layout {
            width: width.ceil(),
            height: height.ceil(),
            buttons,
            verdict: content.verdict,
            more: content.more,
            pieces,
        })
    }

    pub fn forget_window(&mut self) {
        self.target = None;
    }

    pub fn paint(
        &mut self,
        window: HWND,
        size: (i32, i32),
        unit: f32,
        layout: &Layout,
        theme: &Theme,
        pointed: Option<Action>,
    ) -> Result<()> {
        let target = match &self.target {
            Some(target) => target.clone(),
            None => self.connect(window, size, unit)?,
        };
        let result = self.draw(&target, layout, theme, pointed);
        self.target = result.is_ok().then_some(target);
        result
    }

    fn connect(&self, window: HWND, size: (i32, i32), unit: f32) -> Result<ID2D1HwndRenderTarget> {
        unsafe {
            self.draw.CreateHwndRenderTarget(
                &D2D1_RENDER_TARGET_PROPERTIES {
                    dpiX: 96.0 * unit,
                    dpiY: 96.0 * unit,
                    ..Default::default()
                },
                &D2D1_HWND_RENDER_TARGET_PROPERTIES {
                    hwnd: window,
                    pixelSize: D2D_SIZE_U {
                        width: size.0 as u32,
                        height: size.1 as u32,
                    },
                    ..Default::default()
                },
            )
        }
    }

    fn draw(
        &self,
        target: &ID2D1HwndRenderTarget,
        layout: &Layout,
        theme: &Theme,
        pointed: Option<Action>,
    ) -> Result<()> {
        let brush = |rgb: u32| -> Result<ID2D1SolidColorBrush> {
            unsafe { target.CreateSolidColorBrush(&color(rgb), None) }
        };
        let tone = brush(theme.tone(layout.verdict))?;
        let text = brush(theme.text)?;
        let quiet = brush(theme.quiet)?;
        let link = brush(theme.link)?;
        unsafe {
            target.BeginDraw();
            target.Clear(Some(&color(theme.back)));
            if let Some((_, area)) = layout
                .buttons
                .iter()
                .find(|(action, _)| Some(*action) == pointed)
            {
                let shape = D2D1_ROUNDED_RECT {
                    rect: *area,
                    radiusX: 5.0,
                    radiusY: 5.0,
                };
                target.FillRoundedRectangle(&shape, &brush(theme.pressed)?);
            }
            let corner = (PAD, (HEAD - ICON) / 2.0);
            self.mark(
                target,
                Some(layout.verdict),
                theme,
                corner,
                ICON,
                (0.0, 0.0),
            )?;
            if layout.more {
                let line = brush(theme.line)?;
                target.DrawLine(
                    point((PAD, HEAD)),
                    point((layout.width - PAD, HEAD)),
                    &line,
                    1.0,
                    None,
                );
            }
            for piece in &layout.pieces {
                let ink = match piece.ink {
                    Ink::Text => &text,
                    Ink::Quiet => &quiet,
                    Ink::Link => &link,
                    Ink::Strong if layout.verdict == Verdict::Unsafe => &tone,
                    Ink::Strong => &text,
                };
                target.DrawTextLayout(
                    point((piece.x, piece.y)),
                    &piece.text,
                    ink,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                );
            }
            target.EndDraw(None, None)
        }
    }

    pub fn canvas(&self, canvas: HDC, area: RECT, unit: f32) -> Result<ID2D1DCRenderTarget> {
        unsafe {
            let target = self
                .draw
                .CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_IGNORE,
                    },
                    dpiX: 96.0 * unit,
                    dpiY: 96.0 * unit,
                    ..Default::default()
                })?;
            target.BindDC(canvas, &area)?;
            Ok(target)
        }
    }

    pub fn mark(
        &self,
        target: &ID2D1RenderTarget,
        verdict: Option<Verdict>,
        theme: &Theme,
        corner: (f32, f32),
        size: f32,
        origin: (f32, f32),
    ) -> Result<()> {
        let scale = size / 24.0;
        unsafe {
            let tone = target.CreateSolidColorBrush(&color(theme.tint(verdict)), None)?;
            let mark = target.CreateSolidColorBrush(&color(theme.mark), None)?;
            target.SetTransform(&Matrix3x2 {
                m11: scale,
                m22: scale,
                m31: corner.0 + origin.0,
                m32: corner.1 + origin.1,
                ..Default::default()
            });
            target.FillGeometry(&self.page, &tone, None);
            for (from, to) in mark_lines(verdict) {
                target.DrawLine(point(*from), point(*to), &mark, 2.2, &self.round);
            }
            target.SetTransform(&Matrix3x2::translation(origin.0, origin.1));
        }
        Ok(())
    }

    pub fn text(
        &self,
        text: &str,
        bold: bool,
        size: f32,
        width: f32,
    ) -> Result<(IDWriteTextLayout, D2D_SIZE_F)> {
        let units: Vec<u16> = text.encode_utf16().collect();
        let format = if bold { &self.bold } else { &self.normal };
        let mut metrics = DWRITE_TEXT_METRICS::default();
        let layout = unsafe {
            let layout = self
                .write
                .CreateTextLayout(&units, format, width.min(4000.0), 4000.0)?;
            let all = DWRITE_TEXT_RANGE {
                startPosition: 0,
                length: units.len() as u32,
            };
            layout.SetFontSize(size, all)?;
            layout.GetMetrics(&mut metrics)?;
            layout
        };
        let size = D2D_SIZE_F {
            width: metrics.widthIncludingTrailingWhitespace,
            height: metrics.height,
        };
        Ok((layout, size))
    }
}

pub fn point((x, y): (f32, f32)) -> Vector2 {
    Vector2 { x, y }
}

type Line = ((f32, f32), (f32, f32));

fn mark_lines(verdict: Option<Verdict>) -> &'static [Line] {
    let Some(verdict) = verdict else {
        return &[((8.0, 10.0), (17.0, 10.0)), ((8.0, 14.0), (13.5, 14.0))];
    };
    match verdict {
        Verdict::Safe => &[((8.5, 11.0), (11.2, 13.7)), ((11.2, 13.7), (16.2, 8.3))],
        Verdict::Unsafe => &[((9.0, 7.8), (15.5, 14.3)), ((15.5, 7.8), (9.0, 14.3))],
        Verdict::Unsure => &[((12.3, 6.3), (12.3, 11.3)), ((12.3, 14.5), (12.3, 14.6))],
        Verdict::Unchecked => &[((9.0, 11.0), (15.5, 11.0))],
    }
}

fn page(draw: &ID2D1Factory) -> Result<ID2D1PathGeometry> {
    unsafe {
        let shape = draw.CreatePathGeometry()?;
        let sink = shape.Open()?;
        let corner = |x: f32, y: f32| D2D1_ARC_SEGMENT {
            point: point((x, y)),
            size: D2D_SIZE_F {
                width: 2.0,
                height: 2.0,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_SMALL,
        };
        sink.BeginFigure(point((6.0, 2.0)), D2D1_FIGURE_BEGIN_FILLED);
        sink.AddLines(&[point((15.0, 2.0)), point((21.0, 8.0)), point((21.0, 16.0))]);
        sink.AddArc(&corner(19.0, 18.0));
        sink.AddLines(&[
            point((12.5, 18.0)),
            point((7.5, 22.5)),
            point((7.5, 18.0)),
            point((6.0, 18.0)),
        ]);
        sink.AddArc(&corner(4.0, 16.0));
        sink.AddLine(point((4.0, 4.0)));
        sink.AddArc(&corner(6.0, 2.0));
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        Ok(shape)
    }
}
