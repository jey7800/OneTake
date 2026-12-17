use super::{
    layout::{Face, Layout},
    *,
};
use windows::{Win32::Graphics::Gdi::*, core::w};

const BG: u32 = 0x101720;
const MINT: u32 = 0x55e6bd;
const WHITE: u32 = 0xf3f6fa;
const DIM: u32 = 0x94a6bb;
const STRIP: u32 = 0x202c3b;
fn color(rgb: u32) -> COLORREF {
    COLORREF(rgb.swap_bytes() >> 8)
}

pub(super) fn draw(
    hwnd: HWND,
    size: PhysicalSize<u32>,
    scale: f64,
    bar: bool,
    state: &mut Overlays,
) {
    // Each paint owns its memory DC. Restore selections before deleting GDI resources.
    unsafe {
        let dest = GetDC(Some(hwnd));
        if dest.is_invalid() {
            return;
        }
        let dc = CreateCompatibleDC(Some(dest));
        let (width, height) = (size.width as i32, size.height as i32);
        let bitmap = CreateCompatibleBitmap(dest, width, height);
        if !dc.is_invalid() && !bitmap.is_invalid() {
            let saved = SaveDC(dc);
            SelectObject(dc, HGDIOBJ(bitmap.0));
            SetBkMode(dc, TRANSPARENT);
            let px = |n: i32| (n as f64 * scale).round() as i32;
            let font = px(state.prefs.font as i32);
            let fonts = [(font, 400), (font, 700), (font * 6 / 5, 700), (px(15), 600)].map(
                |(h, weight)| {
                    CreateFontW(
                        -h,
                        0,
                        0,
                        0,
                        weight,
                        0,
                        0,
                        0,
                        DEFAULT_CHARSET,
                        OUT_DEFAULT_PRECIS,
                        CLIP_DEFAULT_PRECIS,
                        ANTIALIASED_QUALITY,
                        0,
                        w!("Segoe UI"),
                    )
                },
            );
            let select = |idx: usize| {
                SelectObject(dc, HGDIOBJ(fonts[idx].0));
            };
            let fill = |left, top, right, bottom, c| {
                SetDCBrushColor(dc, color(c));
                FillRect(
                    dc,
                    &RECT {
                        left,
                        top,
                        right,
                        bottom,
                    },
                    HBRUSH(GetStockObject(DC_BRUSH).0),
                );
            };
            let label = |x, y, s: &str, c| {
                select(3);
                SetTextColor(dc, color(c));
                let _ = TextOutW(dc, px(x), px(y), &s.encode_utf16().collect::<Vec<_>>());
            };
            fill(0, 0, width, height, BG);
            if bar {
                if let Some(b) = state.bar {
                    let rec = b.mode == "REC";
                    let paused = b.mode == "Paused";
                    let red = 0xff776e;
                    let active = if rec || paused { WHITE } else { DIM };
                    let time = b.seconds;
                    fill(0, 0, px(4), height, if rec { red } else { MINT });
                    label(14, 14, b.mode, if rec { red } else { MINT });
                    label(79, 14, &format!("{:02}:{:02}", time / 60, time % 60), WHITE);
                    fill(px(156), px(6), px(236), height - px(6), STRIP);
                    label(
                        172,
                        14,
                        if rec || paused { "Stop" } else { "Record" },
                        if rec || paused {
                            red
                        } else if b.mode == "Ready" {
                            MINT
                        } else {
                            DIM
                        },
                    );
                    label(250, 14, if paused { "Resume" } else { "Pause" }, active);
                    label(
                        333,
                        14,
                        &format!("Mark {}", b.marks),
                        if rec { WHITE } else { DIM },
                    );
                }
            } else {
                let w = state.prefs.width as i32;
                fill(0, 0, width, px(38), STRIP);
                label(14, 9, if state.pass { "Locked" } else { "•  Script" }, MINT);
                if state.pass {
                    label(w - 204, 9, "Ctrl + Alt + L   to unlock", WHITE)
                } else {
                    label(
                        w - 235,
                        9,
                        if state.playing { "Pause" } else { "Play" },
                        WHITE,
                    );
                    label(w - 170, 9, "Top", DIM);
                    label(w - 110, 9, "Lock", DIM);
                    label(w - 50, 9, "Hide", DIM);
                }
                let top = px(48);
                let layout = state.layout.get_or_insert_with(|| {
                    Layout::build(&state.script, width - px(40), font, |face, text| {
                        select(face as usize);
                        let mut size = SIZE::default();
                        let _ = GetTextExtentPoint32W(dc, text, &mut size);
                        size.cx
                    })
                });
                state.end = (layout.height - height + top + px(32)).max(0) as f64 / scale;
                state.offset = state.offset.min(state.end);
                if state.offset >= state.end {
                    state.playing = false
                }
                let progress = state.offset / state.end.max(1.);
                fill(
                    0,
                    height - px(3),
                    (width as f64 * progress) as i32,
                    height,
                    MINT,
                );
                IntersectClipRect(dc, 0, px(40), width, height - px(6));
                let scroll = (state.offset * scale).round() as i32;
                let start = layout
                    .runs
                    .partition_point(|r| r.y + 2 * font < scroll - px(8));
                for run in &layout.runs[start..] {
                    let y = top + run.y - scroll;
                    if y >= height {
                        break;
                    }
                    select(run.face as usize);
                    SetTextColor(
                        dc,
                        color(if run.face == Face::Heading {
                            MINT
                        } else if run.face == Face::Bold {
                            0xffda92
                        } else {
                            WHITE
                        }),
                    );
                    let _ = TextOutW(dc, px(20) + run.x, y, &run.text);
                }
            }
            let _ = BitBlt(dest, 0, 0, width, height, Some(dc), 0, 0, SRCCOPY);
            let _ = RestoreDC(dc, saved);
            for f in fonts {
                let _ = DeleteObject(HGDIOBJ(f.0));
            }
        }
        let _ = DeleteDC(dc);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        ReleaseDC(Some(hwnd), dest);
    }
}
